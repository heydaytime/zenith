pub(crate) fn fit(width: f64, height: f64, max_pixels: u32, max_side: u32) -> [u32; 2] {
    let (width, height) = (width.max(1.0), height.max(1.0));
    let side = f64::from(max_side.max(1));
    let scale = (f64::from(max_pixels.max(1)) / (width * height))
        .sqrt()
        .min(side / width)
        .min(side / height)
        .min(1.0);
    [width, height].map(|length| ((length * scale).round().clamp(1.0, side)) as u32)
}

#[cfg(test)]
mod tests {
    use super::fit;

    const UHD: u32 = 3840 * 2160;

    #[test]
    fn one_cap_keeps_the_aspect_and_the_limits() {
        let cases = [
            ((1300.0, 1300.0), UHD, 8192, [1300, 1300]),
            ((5120.0, 2880.0), UHD, 8192, [3840, 2160]),
            ((3024.0, 1720.0), UHD, 8192, [3024, 1720]),
            ((12000.0, 600.0), UHD, 8192, [8192, 410]),
            ((600.0, 12000.0), UHD, 8192, [410, 8192]),
            ((0.0, 0.0), UHD, 8192, [1, 1]),
            ((2000.0, 1000.0), 1, 8192, [1, 1]),
            ((1.0, 100_000.0), UHD, 8192, [1, 8192]),
        ];
        for ((width, height), max_pixels, max_side, expected) in cases {
            assert_eq!(
                fit(width, height, max_pixels, max_side),
                expected,
                "{width}x{height} under {max_pixels} pixels and {max_side} a side"
            );
        }
    }
}
