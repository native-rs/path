//! Fonts embedded for rendering Path benchmark reports.

pub static FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/BricolageGrotesque96pt-SemiBold.otf"),
    include_bytes!("../assets/fonts/BricolageGrotesque-Regular.otf"),
    include_bytes!("../assets/fonts/Doto-Black.ttf"),
];

#[cfg(test)]
mod tests {
    #[test]
    fn the_fonts_are_there() {
        for f in super::FONTS {
            assert!(f.len() > 10_000 && (f.starts_with(b"OTTO") || f.starts_with(&[0, 1, 0, 0])));
        }
    }
}
