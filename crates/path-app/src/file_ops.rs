#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_list_keeps_unicode_names_and_double_terminator() {
        let payload = drop_payload(&[PathBuf::from(r"C:\Проект\кадр.png"), PathBuf::from(r"D:\Тест.txt")]).unwrap();
        assert_eq!(u32::from_le_bytes(payload[..4].try_into().unwrap()), 20);
        let data: Vec<_> = payload[20..].chunks_exact(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect();
        assert!(data.ends_with(&[0, 0]));
        let files = data.split(|code| *code == 0).filter(|path| !path.is_empty())
            .map(|path| String::from_utf16(path).unwrap()).collect::<Vec<_>>();
        assert_eq!(files, [r"C:\Проект\кадр.png", r"D:\Тест.txt"]);
    }
}
