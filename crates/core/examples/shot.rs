use d4dps_core::{Config, OwnedFrame, Pipeline};
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let img = image::open(&path).unwrap().to_rgba8();
    let f = OwnedFrame::from_rgba_image(&img, 0.0);
    let cfg = Config::load_or_default(std::env::args().nth(2).as_deref().map(std::path::Path::new))
        .unwrap();
    let mut p = Pipeline::from_config(cfg).unwrap();
    p.process(&f.view());
    let cs = p.components();
    println!("components: {}", cs.comps.len());
    for c in &cs.comps {
        if c.h() >= 10 {
            println!(
                "  x{} y{} w{} h{} cls{} area{}",
                c.x0,
                c.y0,
                c.w(),
                c.h(),
                c.class,
                c.area
            );
        }
    }
    for d in &p.detections {
        println!(
            "DET {} at {:.0},{:.0} h{:.0} score {:.3}",
            d.text,
            d.cx(),
            d.cy(),
            d.h(),
            d.score
        );
    }
}
#[allow(dead_code)]
fn unused() {}
