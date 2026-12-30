use egui_kittest::Harness;
use labsgraphics_ui_egui::{LabsGraphicsApp, Services};

#[test]
fn splash_shows_then_goes() {
    let mut h: Harness<'static, Box<LabsGraphicsApp>> = Harness::builder().with_size(egui::vec2(900.0, 518.0)).build_eframe(|cc| {
        LabsGraphicsApp::setup_context(&cc.egui_ctx, Default::default());
        let mut app = LabsGraphicsApp::with_context(cc.egui_ctx.clone(), labsgraphics_engine::Session::new(), Services::default());
        app.show_splash(egui::ViewportBuilder::default());
        app
    });
    h.run_steps(2);
    let first = h.render().expect("render");
    std::thread::sleep(std::time::Duration::from_millis(4200));
    h.run_steps(4);
    let after = h.render().expect("render");
    // The splash is mostly white; the app that replaces it is dark.
    assert!(first.get_pixel(5, 5).0[0] > 240 && after.get_pixel(450, 400).0[0] < 100);
}
