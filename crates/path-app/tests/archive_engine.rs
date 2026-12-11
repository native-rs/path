use path_archive::{Format, compress, extract, list};
use std::fs;

#[test]
fn archives_support_unicode_paths_and_extract_without_overwriting_existing_files() {
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("Проект");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("Смета.txt"), b"stored contents").unwrap();
    let output = scratch.path().join("backup.zip");
    compress(&[project], &output, Format::Zip, 5, &mut |_| {}, &|| false).unwrap();
    let members = list(&output).unwrap();
    assert!(members.iter().any(|entry| entry.path == "Проект/Смета.txt"));

    let destination = scratch.path().join("out");
    let old_project = destination.join("Проект");
    fs::create_dir_all(&old_project).unwrap();
    let old = old_project.join("Смета.txt");
    fs::write(&old, b"keep existing contents").unwrap();
    extract(&output, &destination, &mut |_| {}, &|| false).unwrap();

    assert_eq!(fs::read(old).unwrap(), b"keep existing contents");
    assert_eq!(
        fs::read(old_project.join("Смета (2).txt")).unwrap(),
        b"stored contents"
    );
}

#[test]
fn common_archive_engines_list_and_extract_the_same_file() {
    let scratch = tempfile::tempdir().unwrap();
    let sample = scratch.path().join("Отчёт.txt");
    fs::write(&sample, b"archive sample").unwrap();
    for format in [Format::SevenZ, Format::TarGz] {
        let output = scratch
            .path()
            .join(format!("sample.{}", format.extension()));
        let destination = scratch.path().join(format.extension());
        compress(&[sample.clone()], &output, format, 5, &mut |_| {}, &|| {
            false
        })
        .unwrap();
        assert!(
            list(&output)
                .unwrap()
                .iter()
                .any(|entry| entry.path == "Отчёт.txt")
        );
        extract(&output, &destination, &mut |_| {}, &|| false).unwrap();
        assert_eq!(
            fs::read(destination.join("Отчёт.txt")).unwrap(),
            b"archive sample"
        );
    }
}
