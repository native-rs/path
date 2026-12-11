#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_a_small_image_and_retains_dimensions() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("Полосы.png");
        image::ImageBuffer::from_pixel(19, 11, image::Rgba([4u8, 33, 72, 255])).save(&file).unwrap();
        let Preview::Image { image, dimensions } = load(&file).unwrap() else { panic!("expected an image"); };
        assert_eq!(dimensions, (19, 11));
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[72, 33, 4, 255]);
    }
}
