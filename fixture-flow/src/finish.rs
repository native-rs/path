//! Publish without replacement. Cleanup never removes a source directory recursively.
use super::*;
use std::collections::HashMap;

fn output(root: &Path, rel: &Path) -> PathBuf {
    if rel.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(rel)
    }
}

// Parents sort before descendants. Keep the actual names if incoming children
// collide with existing files or with a different kind of object.
pub(super) fn merge(p: &Plan, data: &Path, target: &Path) -> io::Result<Vec<PathBuf>> {
    let mut names = HashMap::<PathBuf, PathBuf>::new();
    let mut targets = Vec::with_capacity(p.entries.len());
    for item in &p.entries {
        let rel = item
            .path
            .strip_prefix(&p.src)
            .map_err(|_| invalid("Вне исходной папки"))?;
        let mut dest = if rel.as_os_str().is_empty() {
            target.to_owned()
        } else {
            let parent = names
                .get(item.path.parent().unwrap())
                .ok_or_else(|| invalid("Не найдена папка"))?;
            if !regular(parent)?.is_dir() {
                return Err(invalid("Папка назначения изменена"));
            }
            parent.join(item.path.file_name().unwrap())
        };
        if dest.try_exists()? && !(item.dir && regular(&dest)?.is_dir()) {
            dest = distinct_name(&dest, item.dir)?;
        }
        if item.dir {
            ensure_dir(&dest)?;
            names.insert(item.path.clone(), dest.clone());
        } else {
            rename_new(&data.join(rel), &dest)?;
        }
        targets.push(dest);
    }
    for item in p.entries.iter().rev().filter(|x| x.dir) {
        fs::remove_dir(output(data, item.path.strip_prefix(&p.src).unwrap()))?;
    }
    Ok(targets)
}

#[cfg(windows)]
fn open_original(path: &Path, dir: bool) -> io::Result<File> {
    use std::os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    use windows_sys::Win32::{Foundation::GENERIC_READ, Storage::FileSystem::*};
    let f = File::options()
        .access_mode(GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let attrs = f.metadata()?.file_attributes();
    if attrs & (FILE_ATTRIBUTE_ENCRYPTED | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        return Err(invalid("Зашифрованный файл или ссылка. Исходник сохранён"));
    }
    // Query the opened object itself. Never remove originals if we cannot
    // account for alternate streams, including streams attached to folders.
    let mut data = [0u64; 512];
    let ptr = data.as_mut_ptr().cast();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            f.as_raw_handle(),
            FileStreamInfo,
            ptr,
            std::mem::size_of_val(&data) as u32,
        )
    };
    if ok == 0 {
        let err = io::Error::last_os_error();
        if dir && err.raw_os_error() == Some(38) {
            return Ok(f);
        }
        return Err(err);
    }
    let stream = unsafe { &*ptr.cast::<FILE_STREAM_INFO>() };
    let len = stream.StreamNameLength as usize;
    if stream.NextEntryOffset != 0 || len > 64 || (len == 0 && !dir) {
        return Err(invalid(
            "У объекта есть дополнительные потоки. Исходник сохранён",
        ));
    }
    if len != 0 {
        let name = unsafe {
            std::slice::from_raw_parts(
                data.as_ptr()
                    .cast::<u8>()
                    .add(std::mem::offset_of!(FILE_STREAM_INFO, StreamName))
                    .cast::<u16>(),
                len / 2,
            )
        };
        if !name.iter().copied().eq("::$DATA".encode_utf16()) {
            return Err(invalid(
                "У объекта есть дополнительные потоки. Исходник сохранён",
            ));
        }
    }
    Ok(f)
}
#[cfg(windows)]
fn remove_checked(file: &File, _path: &Path, _dir: bool) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::*;
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&info as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
#[cfg(unix)]
fn open_original(path: &Path, _dir: bool) -> io::Result<File> {
    File::open(path)
}
#[cfg(unix)]
fn remove_checked(file: &File, path: &Path, dir: bool) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let a = file.metadata()?;
    let b = regular(path)?;
    if a.dev() != b.dev() || a.ino() != b.ino() {
        return Err(invalid("Источник изменён"));
    }
    if dir {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

pub(super) fn retire(p: &Plan, target: &Path, mapped: Option<&[PathBuf]>) -> io::Result<()> {
    let mut a = vec![0; CHUNK];
    let mut b = vec![0; CHUNK];
    for (i, item) in p.entries.iter().enumerate().rev() {
        let original = &item.path;
        let dest = mapped.map_or_else(
            || output(target, original.strip_prefix(&p.src).unwrap()),
            |m| m[i].clone(),
        );
        if regular(original)?.is_dir() != item.dir || regular(&dest)?.is_dir() != item.dir {
            return Err(invalid("Тип объекта изменился"));
        }
        let mut source = open_original(original, item.dir)?;
        if item.dir {
            remove_checked(&source, original, true)?;
            continue;
        }
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        let mut copy = options.open(&dest)?;
        if source.metadata()?.len() != item.size
            || copy.metadata()?.len() != item.size
            || source.metadata()?.modified()? != item.modified
        {
            return Err(invalid("Размер или время изменения не совпадает"));
        }
        let mut left = item.size;
        while left > 0 {
            let n = left.min(CHUNK as u64) as usize;
            source.read_exact(&mut a[..n])?;
            copy.read_exact(&mut b[..n])?;
            if a[..n] != b[..n] {
                return Err(invalid("Содержимое изменилось"));
            }
            left -= n as u64;
        }
        if source.metadata()?.modified()? != item.modified || copy.metadata()?.len() != item.size {
            return Err(invalid("Содержимое изменилось"));
        }
        remove_checked(&source, original, false)?;
        drop(source);
        drop(copy);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_copy_cannot_retire_source() {
        let d = tempfile::tempdir().unwrap();
        let source = d.path().join("отчёт");
        let target = d.path().join("копия");
        fs::write(&source, b"abcdef").unwrap();
        fs::write(&target, b"abcdeg").unwrap();
        let item = Item {
            path: source.clone(),
            dir: false,
            size: 6,
            modified: source.metadata().unwrap().modified().unwrap(),
        };
        let plan = Plan {
            src: source.clone(),
            size: 6,
            entries: vec![item],
        };
        assert!(retire(&plan, &target, None).is_err());
        assert_eq!(fs::read(&source).unwrap(), b"abcdef");
    }

    #[cfg(windows)]
    #[test]
    fn alternate_streams_block_source_removal() {
        let d = tempfile::tempdir().unwrap();
        let source = d.path().join("report");
        fs::write(&source, b"report").unwrap();
        assert!(open_original(&source, false).is_ok());
        fs::write(d.path().join("report:extra"), b"important").unwrap();
        assert!(open_original(&source, false).is_err());
        assert_eq!(
            fs::read(d.path().join("report:extra")).unwrap(),
            b"important"
        );
    }
}
