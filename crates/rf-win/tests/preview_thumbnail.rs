use rf_win::thumbs::{Kind, Request, ThumbPool};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[test]
fn preview_returns_file_content_and_reports_decode_failure() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("path-preview-{}-{unique}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let raster = dir.join("sample.png");
    let vector = dir.join("sample.svg");
    let broken = dir.join("broken.png");
    image::RgbaImage::from_pixel(48, 32, image::Rgba([31, 83, 207, 255]))
        .save(&raster)
        .unwrap();
    std::fs::write(&vector, r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="32"><rect width="48" height="32" fill="red"/></svg>"#).unwrap();
    std::fs::write(&broken, b"not an image").unwrap();

    let (send, receive) = mpsc::channel();
    let pool = ThumbPool::new(1, move |result| {
        let _ = send.send(result);
    });
    let picture = |path: &Path, key: u64| {
        let mut request = Request::new(key, path.to_owned(), 64, Kind::ThumbnailOnly);
        request.urgent = true;
        pool.request(request);
        let response = receive
            .recv_timeout(Duration::from_secs(15))
            .expect("preview worker timed out");
        assert_eq!(response.key, key);
        assert!(response.urgent && !response.dropped);
        response.image
    };
    let png = picture(&raster, 1).expect("missing PNG content");
    let svg = picture(&vector, 2).expect("missing SVG content");
    assert!(
        picture(&broken, 3).is_none(),
        "a file-type icon cannot stand in for image content"
    );
    for (image, expected) in [(png, [207, 83, 31, 255]), (svg, [0, 0, 255, 255])] {
        let middle = ((image.height / 2 * image.width + image.width / 2) * 4) as usize;
        assert_eq!(&image.data[middle..middle + 4], &expected);
    }
    std::fs::remove_file(broken).unwrap();
    std::fs::remove_file(vector).unwrap();
    std::fs::remove_file(raster).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn association_icons_work_without_a_backing_file() {
    let dir = tempfile::tempdir().unwrap();
    let (send, receive) = mpsc::channel();
    let pool = ThumbPool::new(1, move |result| { let _ = send.send(result); });
    for (key, name, directory, size) in [(1, "folder", true, 128), (2, "item.txt", false, 32), (3, "item", false, 16)] {
        let path = dir.path().join(name);
        pool.request(Request::new(key, path.clone(), size, Kind::TypeIcon { directory }));
        let response = receive.recv_timeout(Duration::from_secs(15)).expect("shell icon worker timed out");
        assert_eq!(response.key, key);
        let icon = response.image.expect("missing shell association icon");
        assert!(icon.width > 0 && icon.width <= size && icon.height > 0 && icon.height <= size);
        assert!(icon.data.chunks_exact(4).any(|p| p[3] > 0));
        assert!(!path.exists());
    }
}
