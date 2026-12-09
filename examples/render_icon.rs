//! Rasterises an SVG to raw RGBA (straight alpha): used by tools/icon.py.
//!
//!     cargo run --release --example render_icon -- in.svg 1024 out.rgba
use resvg::{tiny_skia, usvg};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, input, size, output] = args.as_slice() else {
        eprintln!("usage: render_icon <in.svg> <size> <out.rgba>");
        std::process::exit(2);
    };
    let size: u32 = size.parse().expect("size");
    let data = std::fs::read(input).expect("read svg");
    let tree = usvg::Tree::from_data(&data, &usvg::Options::default()).expect("parse svg");
    let mut pixmap = tiny_skia::Pixmap::new(size, size).unwrap();
    let scale = size as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    std::fs::write(output, rgba).expect("write");
}
