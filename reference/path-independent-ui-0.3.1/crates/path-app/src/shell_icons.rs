//! Windows Shell drawings for files, pinned places and drives.
//! Icon sizing and cache identity follow rustyfiles' `thumbs.rs` and `image_cache.rs`.

use gpui::RenderImage;
use native_fs::Entry;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};
use windows::{
    Win32::{
        Foundation::SIZE,
        Graphics::Gdi::{
            BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC,
            GetDIBits, GetObjectW, HBITMAP, HGDIOBJ, ReleaseDC,
        },
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_BIGGERSIZEOK,
            SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY,
        },
    },
    core::{HRESULT, PCWSTR},
};

const CACHE_LIMIT: usize = 384;
const REQUEST_LIMIT: usize = 64;
const DEFAULT_ICON_PIXELS: u32 = 48;
const E_PENDING: HRESULT = HRESULT(0x8000_000a_u32 as i32);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum IconSize {
    List(u32),
    Grid(u32),
}

impl IconSize {
    fn pixels(self) -> u32 {
        match self {
            Self::List(pixels) | Self::Grid(pixels) => pixels,
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum IconKey {
    Location(PathBuf, IconSize),
    Folder(IconSize),
    OwnIcon(PathBuf, Option<SystemTime>, IconSize),
    FileType(String, IconSize),
    Thumbnail {
        path: PathBuf,
        modified: Option<SystemTime>,
        length: Option<u64>,
        pixels: u32,
        folder: bool,
    },
}

impl IconKey {
    pub fn location(path: PathBuf) -> Self {
        Self::Location(path, IconSize::List(DEFAULT_ICON_PIXELS))
    }

    pub fn file(path: &Path, entry: &Entry, pixels: u32) -> Self {
        Self::file_at(path, entry, IconSize::List(pixels.clamp(12, 192)))
    }

    fn file_at(path: &Path, entry: &Entry, size: IconSize) -> Self {
        if entry.is_dir() {
            return if entry.may_have_custom_folder_icon() {
                Self::OwnIcon(path.to_owned(), entry.modified, size)
            } else {
                Self::Folder(size)
            };
        }
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(
            extension.as_str(),
            "exe"
                | "lnk"
                | "url"
                | "ico"
                | "cur"
                | "ani"
                | "scr"
                | "cpl"
                | "msc"
                | "appref-ms"
                | "website"
        ) {
            Self::OwnIcon(path.to_owned(), entry.modified, size)
        } else {
            Self::FileType(extension, size)
        }
    }
}

type Icon = Arc<RenderImage>;
type Request = (u64, IconKey, PathBuf);
pub type Response = (u64, IconKey, Option<Icon>);

#[derive(Default)]
struct Cache {
    generation: u64,
    images: HashMap<IconKey, Option<Icon>>,
    pending: HashSet<IconKey>,
    order: VecDeque<IconKey>,
}

impl Cache {
    fn refresh(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.images.retain(|key, image| {
            image.is_some() && matches!(key, IconKey::Folder(_) | IconKey::FileType(_, _))
        });
        self.order.retain(|key| self.images.contains_key(key));
        self.pending.clear();
    }

    fn receive(&mut self, (generation, key, image): Response, limit: usize) {
        if generation != self.generation {
            return;
        }
        self.pending.remove(&key);
        if self.images.len() >= limit {
            if let Some(old) = self.order.pop_front() {
                self.images.remove(&old);
            }
        }
        self.order.push_back(key.clone());
        self.images.insert(key, image);
    }
}

struct ImagePool {
    request: async_channel::Sender<Request>,
    cache: RefCell<Cache>,
    limit: usize,
}

impl ImagePool {
    fn new(send: async_channel::Sender<Response>, queue: usize, limit: usize) -> Self {
        let (request, work) = async_channel::bounded::<Request>(queue);
        for _ in 0..2 {
            let work = work.clone();
            let send = send.clone();
            std::thread::spawn(move || {
                while let Ok((generation, key, path)) = work.recv_blocking() {
                    let image = match &key {
                        IconKey::Thumbnail {
                            pixels,
                            folder: true,
                            ..
                        } => load_folder_thumbnail(&path, *pixels),
                        IconKey::Thumbnail {
                            pixels,
                            folder: false,
                            ..
                        } => load_thumbnail(&path, *pixels),
                        IconKey::Location(_, size)
                        | IconKey::FileType(_, size)
                        | IconKey::Folder(size)
                        | IconKey::OwnIcon(_, _, size) => load_icon(&path, size.pixels()),
                    };
                    if send.send_blocking((generation, key, image)).is_err() {
                        break;
                    }
                }
            });
        }
        Self {
            request,
            cache: RefCell::default(),
            limit,
        }
    }

    fn image(&self, key: IconKey, path: &Path) -> Option<Icon> {
        let mut cache = self.cache.borrow_mut();
        if let Some(icon) = cache.images.get(&key) {
            return icon.clone();
        }
        if !cache.pending.contains(&key)
            && self
                .request
                .try_send((cache.generation, key.clone(), path.to_owned()))
                .is_ok()
        {
            cache.pending.insert(key);
        }
        None
    }

    fn receive(&mut self, response: Response) {
        self.cache.get_mut().receive(response, self.limit);
    }
}

pub struct ShellIcons {
    icons: ImagePool,
    grid: ImagePool,
}

impl ShellIcons {
    pub fn new() -> (Self, async_channel::Receiver<Response>) {
        let (send, receive) = async_channel::bounded(REQUEST_LIMIT);
        (
            Self {
                icons: ImagePool::new(send.clone(), REQUEST_LIMIT, CACHE_LIMIT),
                grid: ImagePool::new(send, 48, 144),
            },
            receive,
        )
    }

    pub fn image(&self, key: IconKey, path: &Path) -> Option<Icon> {
        self.icons.image(key, path)
    }

    pub fn grid_icon(&self, path: &Path, entry: &Entry, pixels: u32) -> Option<Icon> {
        let pixels = pixels.clamp(64, 192);
        self.grid
            .image(IconKey::file_at(path, entry, IconSize::Grid(pixels)), path)
    }

    pub fn thumbnail(
        &self,
        path: &Path,
        modified: Option<SystemTime>,
        length: Option<u64>,
        pixels: u32,
        folder: bool,
    ) -> Option<Icon> {
        if folder
            && !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
            if matches!(prefix.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
        {
            return None;
        }
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !folder
            && !matches!(
                ext.as_str(),
                "png"
                    | "jpeg"
                    | "jpg"
                    | "webp"
                    | "bmp"
                    | "gif"
                    | "tif"
                    | "tiff"
                    | "ico"
                    | "heic"
                    | "avif"
                    | "pdf"
                    | "mp4"
                    | "mov"
                    | "avi"
                    | "mkv"
                    | "webm"
            )
        {
            return None;
        }
        let key = IconKey::Thumbnail {
            path: path.to_owned(),
            modified,
            length,
            pixels: pixels.clamp(48, 192),
            folder,
        };
        self.grid.image(key, path)
    }

    pub fn refresh(&mut self) {
        self.icons.cache.get_mut().refresh();
        self.grid.cache.get_mut().refresh();
    }

    pub fn receive(&mut self, response: Response) {
        match response.1 {
            IconKey::Thumbnail { .. } => self.grid.receive(response),
            IconKey::Location(_, IconSize::Grid(_))
            | IconKey::FileType(_, IconSize::Grid(_))
            | IconKey::Folder(IconSize::Grid(_))
            | IconKey::OwnIcon(_, _, IconSize::Grid(_)) => self.grid.receive(response),
            _ => self.icons.receive(response),
        }
    }
}

pub fn load_icon(path: &Path, pixels: u32) -> Option<Icon> {
    let standard_sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let request = standard_sizes
        .into_iter()
        .find(|&size| size >= pixels)
        .unwrap_or(256);
    if request <= DEFAULT_ICON_PIXELS {
        return load_shell_drawing(path, request, pixels, SIIGBF_ICONONLY, false);
    }
    load_shell_drawing(
        path,
        request,
        pixels,
        SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        false,
    )
    .or_else(|| load_shell_drawing(path, request, pixels, SIIGBF_ICONONLY, false))
}

pub fn load_thumbnail(path: &Path, pixels: u32) -> Option<Icon> {
    load_shell_drawing(
        path,
        pixels,
        pixels,
        SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT,
        true,
    )
}

pub fn load_folder_thumbnail(path: &Path, pixels: u32) -> Option<Icon> {
    load_shell_drawing(
        path,
        pixels,
        pixels,
        SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK | SIIGBF_RESIZETOFIT,
        false,
    )
}

fn load_shell_drawing(
    path: &Path,
    request: u32,
    pixels: u32,
    flags: SIIGBF,
    allow_opaque: bool,
) -> Option<Icon> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .ok()?;
    let _com = ComThread;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None) }.ok()?;
    let size = SIZE {
        cx: request as i32,
        cy: request as i32,
    };
    let mut result = unsafe { factory.GetImage(size, flags) };
    // Shell can report a pending image while another worker fills its cache.
    for delay_ms in [8, 24] {
        if !matches!(&result, Err(error) if error.code() == E_PENDING) {
            break;
        }
        std::thread::sleep(Duration::from_millis(delay_ms));
        result = unsafe { factory.GetImage(size, flags) };
    }
    let bitmap = Bitmap(result.ok()?);
    let mut data = bitmap_pixels(bitmap.0, allow_opaque)?;
    if flags.contains(SIIGBF_THUMBNAILONLY)
        && !allow_opaque
        && data.pixels().all(|pixel| pixel[3] == 255)
    {
        return None;
    }
    let longest = data.width().max(data.height());
    if longest > pixels {
        let fit = |side: u32| (side * pixels).div_ceil(longest).max(1);
        data = image::imageops::thumbnail(&data, fit(data.width()), fit(data.height()));
    }
    // Shell bitmaps use premultiplied BGRA, while GPUI takes straight BGRA.
    for pixel in data.as_mut().chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(data)])))
}

struct ComThread;

impl Drop for ComThread {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}

fn bitmap_pixels(bitmap: HBITMAP, allow_opaque: bool) -> Option<image::RgbaImage> {
    let mut info = BITMAP::default();
    let size = std::mem::size_of::<BITMAP>() as i32;
    if unsafe {
        GetObjectW(
            HGDIOBJ(bitmap.0),
            size,
            Some((&mut info as *mut BITMAP).cast()),
        )
    } != size
    {
        return None;
    }
    let (width, height) = (info.bmWidth, info.bmHeight.unsigned_abs());
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let mut headers = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let dc = unsafe { GetDC(None) };
    let lines = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            height,
            Some(pixels.as_mut_ptr().cast()),
            &mut headers,
            DIB_RGB_COLORS,
        )
    };
    unsafe { ReleaseDC(None, dc) };
    if lines != height as i32 {
        return None;
    }
    if pixels.chunks_exact(4).all(|pixel| pixel[3] == 0) {
        if !allow_opaque {
            return None;
        }
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    }
    image::RgbaImage::from_raw(width as u32, height, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_retries_failed_images_and_discards_late_results() {
        let size = IconSize::List(16);
        let shared = IconKey::Folder(size);
        let failed = IconKey::FileType("txt".into(), size);
        let location = IconKey::Location(PathBuf::from(r"C:\Windows"), size);
        let custom = IconKey::OwnIcon(PathBuf::from(r"C:\Projects\Path.lnk"), None, size);
        let image = Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]));
        let mut cache = Cache::default();
        cache.receive((0, shared.clone(), Some(image.clone())), 8);
        cache.receive((0, location.clone(), Some(image.clone())), 8);
        cache.receive((0, failed.clone(), None), 8);
        cache.pending.insert(custom.clone());

        cache.refresh();

        assert!(cache.pending.is_empty());
        assert_eq!(cache.images.len(), 1);
        assert_eq!(cache.order, [shared]);
        cache.pending.insert(custom.clone());
        cache.receive((0, custom.clone(), None), 8);
        assert!(cache.pending.contains(&custom));
        assert!(!cache.images.contains_key(&custom));

        cache.receive((cache.generation, custom.clone(), Some(image)), 8);
        assert!(!cache.pending.contains(&custom));
        assert!(cache.images[&custom].is_some());
    }
}
