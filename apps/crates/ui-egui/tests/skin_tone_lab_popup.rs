//! Skin Tone Lab popup, driven inside the whole app.
use egui_kittest::{Harness, kittest::Queryable};
use labsgraphics_geom::Rect;
use labsgraphics_plugins::{manifest::ParamSpec, registry};
use labsgraphics_ui_egui::{LabsGraphicsApp, Services, skin_tone_lab as lab};
use serde_json::{Value, json};

const WASM: &[u8] = include_bytes!("../../../plugins/skin-tone-lab/plugin/org.luigi.skin-tone-lab.wasm");
type App = Harness<'static, Box<LabsGraphicsApp>>;

fn pixels(h: &App) -> Vec<f32> {
    let st = h.state().session.active().expect("doc");
    st.doc.layer(st.active_layer.expect("layer")).and_then(|l| l.surface()).expect("pixels").read_region(Rect::new(300, 300, 340, 340))
}

fn open(h: &mut App) {
    let id = format!("plugin.filter.{}", lab::ID);
    let reply = labsgraphics_ui_egui::plugin_ui::menu(h.state_mut(), &id, &Value::Null).expect("plug-in item").expect("opens");
    assert_eq!(reply["window"], "skinToneLab");
    h.run_steps(4);
    assert_eq!(lab::healthy(h.state()), Some(true));
}

#[test]
fn popup_preview_cancel_escape_ok_and_undo() {
    registry::install_bytes(WASM).expect("installs");
    let mut session = labsgraphics_engine::Session::new();
    session.execute("file.new", json!({"width": 900, "height": 1100})).expect("new");
    session.execute("layer.new.layer", json!({})).expect("layer");
    session
        .edit("paint", |doc, active| {
            let s = doc.layer_mut(active.expect("layer")).and_then(|l| l.surface_mut()).expect("pixels");
            for y in 100..1000 {
                let shade = y as f32 / 3000.0;
                let row: Vec<f32> = [0.40 + shade, 0.22 + shade * 0.7, 0.15 + shade * 0.5, 1.0].repeat(700);
                s.write_region(Rect::new(100, y, 800, y + 1), &row);
            }
            Ok(())
        })
        .expect("paint");
    let mut h: App = Harness::builder().with_size(egui::vec2(1200.0, 800.0)).with_max_steps(64).build_eframe(|cc| {
        LabsGraphicsApp::setup_context(&cc.egui_ctx, Default::default());
        LabsGraphicsApp::with_context(cc.egui_ctx.clone(), session, Services::default())
    });
    h.run_steps(4);
    let before = pixels(&h);

    let started = std::time::Instant::now();
    open(&mut h);
    println!("open: {:?}", started.elapsed());
    let started = std::time::Instant::now();
    lab::set(h.state_mut(), "warmth", json!(40.0));
    lab::set(h.state_mut(), "view", json!("Before and after split"));
    h.run_steps(1);
    println!("one preview update: {:?}", started.elapsed());
    if let Ok(path) = std::env::var("SKIN_LAB_SHOT") {
        h.render().expect("render").save(path).expect("save");
    }
    for label in ["OK", "Cancel", "Reset"] {
        println!("{label}: {:?}", h.get_by_label(label).rect());
    }
    let manifest = registry::get(lab::ID).expect("plugin").manifest().clone();
    for (key, spec) in &manifest.params {
        let tries: Vec<Value> = match spec {
            ParamSpec::Choice { options, .. } => options.iter().map(|o| json!(o)).collect(),
            ParamSpec::Number { max, default, .. } => vec![json!(max), json!(default)],
            ParamSpec::Int { max, default, .. } => vec![json!(max), json!(default)],
            ParamSpec::Bool { default } => vec![json!(!default), json!(default)],
        };
        for v in tries {
            lab::set(h.state_mut(), key, v.clone());
            h.run_steps(1);
            assert_eq!(lab::healthy(h.state()), Some(true), "{key} = {v}");
        }
    }
    assert_eq!(pixels(&h), before, "previewing changes nothing");

    h.get_by_label("Cancel").click();
    h.run_steps(4);
    assert_eq!(lab::healthy(h.state()), None, "Cancel closes");
    assert_eq!(pixels(&h), before, "Cancel");

    open(&mut h);
    lab::set(h.state_mut(), "warmth", json!(80.0));
    h.run_steps(2);
    h.key_press(egui::Key::Escape);
    h.run_steps(4);
    assert_eq!(lab::healthy(h.state()), None, "Escape closes");
    assert_eq!(pixels(&h), before, "Escape");

    open(&mut h);
    lab::set(h.state_mut(), "warmth", json!(80.0));
    lab::set(h.state_mut(), "view", json!("Before and after split"));
    h.run_steps(3);
    lab::set(h.state_mut(), "view", json!("Skin mask preview"));
    h.run_steps(2);
    assert_eq!(pixels(&h), before, "nothing before OK");
    h.get_by_label("OK").click();
    h.run_steps(8);
    assert_eq!(lab::healthy(h.state()), None, "OK closes");
    let after = pixels(&h);
    assert_ne!(after, before, "OK applies");
    assert!(after[0] > after[2], "finished skin colour, not the grey mask");
    h.state_mut().run("edit.undo", json!({})).expect("undo");
    assert_eq!(pixels(&h), before, "one undo restores");
}
