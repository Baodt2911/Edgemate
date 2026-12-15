use std::path::Path;

#[test]
fn tray_template_icons_are_black_with_alpha() {
    let icons = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons");
    for (name, size) in [("tray-template.png", 22u32), ("tray-template@2x.png", 44u32)] {
        let path = icons.join(name);
        let img = image::open(&path).unwrap_or_else(|e| panic!("open {}: {e}", path.display())).to_rgba8();
        assert_eq!((img.width(), img.height()), (size, size), "{name}");

        let total = (size * size) as usize;
        let mut non_zero_alpha = 0usize;
        let mut transparent = 0usize;
        for px in img.pixels() {
            let [r, g, b, a] = px.0;
            if a > 0 {
                non_zero_alpha += 1;
                assert_eq!((r, g, b), (0, 0, 0), "{name}: non-black visible pixel ({r},{g},{b},{a})");
            } else {
                transparent += 1;
            }
        }
        assert!(non_zero_alpha * 10 >= total, "{name}: fewer than 10% visible pixels ({non_zero_alpha}/{total})");
        assert!(transparent > 0, "{name}: icon is fully opaque everywhere");
    }
}
