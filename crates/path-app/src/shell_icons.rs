//! Windows Shell drawings for files, pinned places and drives.

use gpui::RenderImage;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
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
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_ICONONLY,
            SIIGBF_THUMBNAILONLY,
        },
    },
    core::PCWSTR,
};

const CACHE_LIMIT: usize = 384;
const REQUEST_LIMIT: usize = 64;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum IconKey {
    Location(PathBuf),
    FileType(String),
    Thumbnail {
        path: PathBuf,
        modified: Option<SystemTime>,
        length: Option<u64>,
        pixels: u32,
    },
}

impl IconKey {
    pub fn file(path: &Path, directory: bool) -> Self {
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if directory
            || matches!(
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
            )
        {
            Self::Location(path.to_owned())
        } else {
            Self::FileType(extension)
        }
    }
}

type Icon = Arc<RenderImage>;
type Request = (IconKey, PathBuf);
pub type Response = (IconKey, Option<Icon>);

#[derive(Default)]
struct Cache {
    images: HashMap<IconKey, Option<Icon>>,
    pending: HashSet<IconKey>,
    order: VecDeque<IconKey>,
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
                while let Ok((key, path)) = work.recv_blocking() {
                    let image = match &key {
                        IconKey::Thumbnail { pixels, .. } => load_thumbnail(&path, *pixels),
                        _ => load(&path),
                    };
                    if send.send_blocking((key, image)).is_err() {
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
                .try_send((key.clone(), path.to_owned()))
                .is_ok()
        {
            cache.pending.insert(key);
        }
        None
    }

    fn receive(&mut self, (key, image): Response) {
        let cache = self.cache.get_mut();
        cache.pending.remove(&key);
        if cache.images.len() >= self.limit {
            if let Some(old) = cache.order.pop_front() {
                cache.images.remove(&old);
            }
        }
        cache.order.push_back(key.clone());
        cache.images.insert(key, image);
    }
}

pub struct ShellIcons {
    icons: ImagePool,
    thumbnails: ImagePool,
}

impl ShellIcons {
    pub fn new() -> (Self, async_channel::Receiver<Response>) {
        let (send, receive) = async_channel::bounded(REQUEST_LIMIT);
        (
            Self {
                icons: ImagePool::new(send.clone(), REQUEST_LIMIT, CACHE_LIMIT),
                thumbnails: ImagePool::new(send, 24, 96),
            },
            receive,
        )
    }

    pub fn image(&self, key: IconKey, path: &Path) -> Option<Icon> {
        self.icons.image(key, path)
    }

    pub fn thumbnail(
        &self,
        path: &Path,
        modified: Option<SystemTime>,
        length: Option<u64>,
        pixels: u32,
    ) -> Option<Icon> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        if !matches!(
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
        ) {
            return None;
        }
        let key = IconKey::Thumbnail {
            path: path.to_owned(),
            modified,
            length,
            pixels,
        };
        self.thumbnails.image(key, path)
    }

    pub fn receive(&mut self, response: Response) {
        match response.0 {
            IconKey::Thumbnail { .. } => self.thumbnails.receive(response),
            _ => self.icons.receive(response),
        }
    }
}

pub fn load(path: &Path) -> Option<Icon> {
    load_shell_drawing(path, 48, SIIGBF_ICONONLY)
}

pub fn load_thumbnail(path: &Path, pixels: u32) -> Option<Icon> {
    load_shell_drawing(path, pixels.clamp(16, 192), SIIGBF_THUMBNAILONLY)
}

fn load_shell_drawing(path: &Path, pixels: u32, kind: SIIGBF) -> Option<Icon> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .ok()?;
    let _com = ComThread;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None) }.ok()?;
    let pixels = pixels as i32;
    let bitmap = Bitmap(
        unsafe {
            factory.GetImage(
                SIZE {
                    cx: pixels,
                    cy: pixels,
                },
                kind,
            )
        }
        .ok()?,
    );
    let data = bitmap_pixels(bitmap.0, kind == SIIGBF_THUMBNAILONLY)?;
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
    // Shell bitmaps use premultiplied BGRA, while GPUI takes straight BGRA.
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(pixel[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    image::RgbaImage::from_raw(width as u32, height, pixels)
}
