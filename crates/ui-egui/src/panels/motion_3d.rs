//! The Motion workspace's panels from the approved 3D reference: Hierarchy & Scene, Environment & Lighting,
//! 3D Materials & Textures, 3D Text & Mesh Properties and Export.
//!
//! Hierarchy & Scene is real (Stage 3B, step 2): it lists the scene's objects and selects, renames, shows, hides and
//! deletes them, and edits the selected object's transform and material; since Stage 5B it also lists the scene's lights and adds, selects, renames,
//! edits and deletes them, and (Stage 5C) its cameras: Perspective and Orthographic, with position, rotation, focal length or size, a
//! preview and a switch that makes the viewport look through the selected camera. Environment & Lighting is real as of Stage 5A (background, brightness, ground plane, grid). 3D Materials & Textures is real as of Stage 4A (opacity from Stage 4B, image textures from Stage 4C,
//! material management from Stage 4D): it creates, renames, duplicates, selects, edits and deletes the scene's materials,
//! assigns them to one object or to all and previews them, imports PNG and
//! JPEG images into a texture library and gives a material a texture with a scale, position and rotation. 3D Text & Mesh Properties edits a selected 3D text object (Stage 6A to 6D: its text, font, alignment, size, extrusion depth, bevel and the material of its front, back, sides and bevel).
//! Export is real: its buttons run the application's existing export commands, the same ones File › Export runs.

use super::LabsGraphicsApp;

/// What a 3D panel shows while there is no 3D engine behind it.
fn waiting(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        ui.weak(text);
    });
}

/// The Motion project's row at the top of Hierarchy & Scene (Stage 8B): the project's name (editable; a dot after it while there are
/// unsaved changes) and New, Open, Save and Save As, which work on `.lmotion` files (see `scene3d::project`). New, Open and the recent
/// projects, which would throw away unsaved changes, ask first with Save, Don't Save and Cancel (Stage 8C).
fn project_bar(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    use crate::scene3d::project;
    let ctx = ui.ctx().clone();
    let info = project::info(&ctx);
    ui.horizontal(|ui| {
        ui.label("Project");
        let mut name = info.name.clone();
        let room = (ui.available_width() - 18.0).max(40.0);
        let hover = info.path.clone().unwrap_or_else(|| "Not saved to a file yet".to_owned());
        if ui.add(egui::TextEdit::singleline(&mut name).desired_width(room)).on_hover_text(hover).changed() {
            project::set_name(&ctx, &name);
        }
        if info.dirty {
            ui.label("\u{25CF}").on_hover_text("Unsaved changes");
        }
    });
    ui.horizontal_wrapped(|ui| {
        // New, Open and the recent projects ask first (Save / Don't Save / Cancel) when there are unsaved changes.
        if ui.button("New").on_hover_text("Start a new Motion project").clicked() {
            project::guarded(app, project::Pending::New);
        }
        if ui.button("Open...").on_hover_text("Open a Motion project (.lmotion)").clicked() {
            project::guarded(app, project::Pending::Open);
        }
        if ui.button("Save").on_hover_text("Save the project (asks for a file the first time)").clicked() {
            project::save_action(app);
        }
        if ui.button("Save As...").on_hover_text("Save the project to a new .lmotion file").clicked() {
            project::save_as_dialog(app);
        }
    });
    let recent = project::recent(&ctx);
    if !recent.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.weak("Recent:");
            for path in recent.iter().take(5) {
                let label = std::path::Path::new(path).file_name().map_or(path.as_str(), |name| name.to_str().unwrap_or(path));
                if ui.small_button(label).on_hover_text(path).clicked() {
                    project::guarded(app, project::Pending::OpenFile(path.clone()));
                }
            }
        });
    }
    ui.separator();
}

/// Hierarchy & Scene: the scene's objects, one row each (show/hide box and name; a click selects), and under them the
/// selected object's name, its id, its position, rotation, scale and material (editable) and Show/Hide and Delete. Under
/// those, the scene's lights (Stage 5B): add a Point, Directional or Spot light, a row for each light (on/off box and name;
/// a click selects), and for the selected light its name, position, direction, colour, intensity, range and spot angle
/// (where they apply), On/Off and Delete. Under the lights, the scene's cameras (Stage 5C): add a Perspective or Orthographic
/// camera, a row for each, and for the selected one its name, mode, position, rotation, focal length (or size), a preview,
/// View Through Camera and Delete; Back to Scene View ends a camera view. The interface is drawn from a copy of the scene and the changes it asks for
/// run afterwards (the scene cannot be borrowed while widgets read the context).
pub(super) fn hierarchy(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    use crate::scene3d::{Action, apply, outline};
    let ctx = ui.ctx().clone();
    let save_shortcut = ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
    if save_shortcut {
        crate::scene3d::project::save_action(app);
    }
    project_bar(app, ui);
    let view = outline(&ctx);
    let mut actions: Vec<Action> = Vec::new();
    if view.rows.is_empty() {
        waiting(ui, "The scene is empty. Use Add Object in the viewport to put a shape in it.");
    }
    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
        for row in &view.rows {
            ui.horizontal(|ui| {
                let mut visible = row.visible;
                if ui.checkbox(&mut visible, "").on_hover_text("Show or hide this object").changed() {
                    actions.push(Action::Show(row.id, visible));
                }
                let name = if row.name.is_empty() { row.primitive.label() } else { row.name.as_str() };
                if ui.selectable_label(view.selected == Some(row.id), name).clicked() {
                    actions.push(Action::Select(Some(row.id)));
                }
            });
        }
    });
    if let Some(row) = view.selected.and_then(|id| view.rows.iter().find(|row| row.id == id)) {
        ui.separator();
        ui.label("Name");
        let mut name = row.name.clone();
        if ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY)).changed() {
            actions.push(Action::Rename(row.id, name));
        }
        ui.weak(format!("{}  ·  ID {}", row.primitive.label(), row.id));
        // The object's real position: it follows the Move tool's arrows and a value typed here moves the object.
        ui.label("Position");
        let mut position = row.position;
        let mut moved = false;
        ui.horizontal(|ui| {
            for (value, axis) in position.iter_mut().zip(["X", "Y", "Z"]) {
                ui.label(axis);
                moved |= ui.add(egui::DragValue::new(value).speed(0.05).fixed_decimals(2)).changed();
            }
        });
        if moved {
            actions.push(Action::SetPosition(row.id, position));
        }
        // The object's real rotation, in degrees: it follows the Rotate tool's rings and a value typed here turns the object.
        ui.label("Rotation");
        let mut rotation = row.rotation;
        let mut turned = false;
        ui.horizontal(|ui| {
            for (value, axis) in rotation.iter_mut().zip(["X", "Y", "Z"]) {
                ui.label(axis);
                turned |= ui.add(egui::DragValue::new(value).speed(0.5).fixed_decimals(1).suffix("°")).changed();
            }
        });
        if turned {
            actions.push(Action::SetRotation(row.id, rotation));
        }
        // The object's real scale: it follows the Scale tool's handles and a value typed here stretches the object.
        ui.label("Scale");
        let mut size = row.scale;
        let mut stretched = false;
        ui.horizontal(|ui| {
            for (value, axis) in size.iter_mut().zip(["X", "Y", "Z"]) {
                ui.label(axis);
                let field = egui::DragValue::new(value).speed(0.02).fixed_decimals(2).range(crate::scene3d::SCALE_MIN..=crate::scene3d::SCALE_MAX);
                stretched |= ui.add(field).changed();
            }
        });
        if stretched {
            actions.push(Action::SetScale(row.id, size));
        }
        // The material the object is assigned: the scene's materials are made and edited in 3D Materials & Textures.
        ui.label("Material");
        let current = row.material.and_then(|id| view.materials.iter().find(|material| material.id == id));
        let mut choice = row.material;
        egui::ComboBox::from_id_salt(("labsgraphics.motion.object_material", row.id))
            .width(ui.available_width())
            .selected_text(current.map_or("None (object colour)", |material| material.label()))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut choice, None, "None (object colour)");
                for material in &view.materials {
                    ui.selectable_value(&mut choice, Some(material.id), material.label());
                }
            });
        if choice != row.material {
            actions.push(Action::AssignMaterial(row.id, choice));
        }
        if let Some(material) = current {
            let [r, g, b] = material.color;
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                ui.painter().rect_filled(swatch, 2.0, egui::Color32::from_rgb(r, g, b));
                ui.weak(format!("Metallic {:.2}  ·  Roughness {:.2}  ·  Opacity {:.2}", material.metallic, material.roughness, material.opacity));
            });
        }
        {
            use crate::scene3d::FlagTarget;
            let mut casts = row.casts_shadow;
            if ui.checkbox(&mut casts, "Casts shadow").on_hover_text("Whether this object throws a shadow (Environment & Lighting must have shadows on)").changed() {
                actions.push(Action::SetShadowFlag(FlagTarget::ObjectCasts(row.id), casts));
            }
            let mut receives = row.receives_shadow;
            if ui.checkbox(&mut receives, "Receives shadow").on_hover_text("Whether the shadows of other objects fall on this object").changed() {
                actions.push(Action::SetShadowFlag(FlagTarget::ObjectReceives(row.id), receives));
            }
        }
        ui.horizontal(|ui| {
            if ui.button(if row.visible { "Hide" } else { "Show" }).clicked() {
                actions.push(Action::Show(row.id, !row.visible));
            }
            if ui.button("Delete").clicked() {
                actions.push(Action::Delete(row.id));
            }
        });
    }
    animation_section(ui, &view, &mut actions);
    egui::ScrollArea::vertical().id_salt("labsgraphics.motion.lights_scroll").auto_shrink([false, true]).max_height(420.0).show(ui, |ui| {
        lights_section(ui, &view, &mut actions);
        cameras_section(ui, &ctx, &view, &mut actions);
    });
    for action in actions {
        apply(&ctx, action);
    }
}

/// The name a channel goes by in the Animation controls.
fn channel_name(channel: crate::scene3d::Channel) -> &'static str {
    use crate::scene3d::Channel;
    match channel {
        Channel::Position => "Position",
        Channel::Rotation => "Rotation",
        Channel::Scale => "Scale",
        Channel::Focal => "Focal Length",
        Channel::Color => "Colour",
        Channel::Intensity => "Intensity",
        Channel::Range => "Range",
        Channel::SpotAngle => "Spot Angle",
    }
}

/// The channels the Animation controls show for `target`, in order, with their names: an object's Position, Rotation and Scale; a camera's Position,
/// Rotation and Focal Length; a light's Position, Rotation, Colour, Intensity, Range and Spot Angle, those its kind uses (Stage 7D).
fn animation_channels(target: Option<crate::scene3d::Target>, view: &crate::scene3d::Outline) -> Vec<(crate::scene3d::Channel, &'static str)> {
    use crate::scene3d::{Channel, Target, light_supports};
    let wanted: Vec<Channel> = match target {
        Some(Target::Camera(_)) => vec![Channel::Position, Channel::Rotation, Channel::Focal],
        Some(Target::Light(id)) => {
            let kind = view.lights.iter().find(|light| light.id == id).map(|light| light.kind);
            [Channel::Position, Channel::Rotation, Channel::Color, Channel::Intensity, Channel::Range, Channel::SpotAngle]
                .into_iter()
                .filter(|channel| kind.is_some_and(|kind| light_supports(kind, *channel)))
                .collect()
        }
        Some(Target::Object(_)) | None => vec![Channel::Position, Channel::Rotation, Channel::Scale],
    };
    wanted.into_iter().map(|channel| (channel, channel_name(channel))).collect()
}

/// What the line under the timeline says about the picked keyframe: its channel, time and value (in the unit the channel has).
fn key_text(channel: crate::scene3d::Channel, time: f32, value: [f32; 3]) -> String {
    use crate::scene3d::Channel;
    let name = channel_name(channel);
    match channel {
        Channel::Focal => format!("{name} key at {time:.2} s  ({:.1} mm)", value[0]),
        Channel::Intensity => format!("{name} key at {time:.2} s  ({:.2})", value[0]),
        Channel::Range => format!("{name} key at {time:.2} s  ({:.2} units)", value[0]),
        Channel::SpotAngle => format!("{name} key at {time:.2} s  ({:.1}\u{b0})", value[0]),
        Channel::Color => format!("{name} key at {time:.2} s  ({:.0}, {:.0}, {:.0})", value[0], value[1], value[2]),
        Channel::Position | Channel::Rotation | Channel::Scale => format!("{name} key at {time:.2} s  ({:.2}, {:.2}, {:.2})", value[0], value[1], value[2]),
    }
}

/// Stage 7A: the Animation part of Hierarchy & Scene: Play / Pause / Stop, the playhead time and the length, a small timeline (a ruler with
/// the playhead and one row of keyframes for each of the selected object's Position, Rotation and Scale, or the selected camera's Position, Rotation and Focal Length; a click on a keyframe picks it,
/// a click or drag anywhere else moves the playhead), buttons to key the selected object at the playhead and to delete the picked keyframe.
/// Stage 7D: a selected light is animated too, with the rows its kind uses: Position, Rotation, Colour, Intensity, Range and Spot Angle (a Point light has
/// no rotation or angle, a Directional light no position, range or angle).
/// The changes it asks for are pushed to `actions` and run by the caller. Playback runs while this panel is drawn.
fn animation_section(ui: &mut egui::Ui, view: &crate::scene3d::Outline, actions: &mut Vec<crate::scene3d::Action>) {
    use crate::scene3d::{Action, CameraMode, Channel, DURATION_MAX, DURATION_MIN, Interp, KeyRef, Target};
    const PAD: f32 = 8.0;
    const RULER: f32 = 16.0;
    const ROW: f32 = 16.0;
    let anim = &view.animation;
    egui::CollapsingHeader::new("Animation").id_salt("labsgraphics.motion.animation").default_open(true).show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.button(if anim.playing { "Pause" } else { "Play" }).clicked() {
                actions.push(Action::AnimPlay(!anim.playing));
            }
            if ui.button("Stop").clicked() {
                actions.push(Action::AnimStop);
            }
            let mut looping = anim.looping;
            if ui.checkbox(&mut looping, "Loop").changed() {
                actions.push(Action::AnimLoop(looping));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Time");
            let mut time = anim.time;
            if ui.add(egui::DragValue::new(&mut time).speed(0.01).range(0.0..=anim.duration).fixed_decimals(2).suffix(" s")).changed() {
                actions.push(Action::AnimSetTime(time));
            }
            ui.label("Length");
            let mut duration = anim.duration;
            if ui.add(egui::DragValue::new(&mut duration).speed(0.05).range(DURATION_MIN..=DURATION_MAX).fixed_decimals(1).suffix(" s")).changed() {
                actions.push(Action::AnimDuration(duration));
            }
        });
        // Stage 7C and 7D: the animation acts on the selected light, camera or object (one thing is selected at a time).
        let selected: Option<Target> = view
            .selected_light
            .filter(|id| view.lights.iter().any(|light| light.id == *id))
            .map(Target::Light)
            .or_else(|| view.selected_camera.filter(|id| view.cameras.iter().any(|camera| camera.id == *id)).map(Target::Camera))
            .or_else(|| view.selected.filter(|id| view.rows.iter().any(|row| row.id == *id)).map(Target::Object));
        let channels = animation_channels(selected, view);
        let height = RULER + ROW * channels.len() as f32 + 4.0;
        let (response, painter) = ui.allocate_painter(egui::vec2(ui.available_width().max(60.0), height), egui::Sense::click_and_drag());
        let rect = response.rect;
        let span = (rect.width() - 2.0 * PAD).max(1.0);
        let x_of = |time: f32| rect.left() + PAD + time / anim.duration.max(f32::EPSILON) * span;
        let time_of = |x: f32| ((x - rect.left() - PAD) / span * anim.duration).clamp(0.0, anim.duration);
        let row_y = |row: usize| rect.top() + RULER + ROW * (row as f32 + 0.5);
        let ink = ui.visuals().text_color();
        painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        let seconds = anim.duration.ceil().max(1.0) as usize;
        let every = seconds.div_ceil(12).max(1);
        for second in (0..=seconds).step_by(every) {
            let x = x_of((second as f32).min(anim.duration));
            painter.line_segment([egui::pos2(x, rect.top() + RULER - 5.0), egui::pos2(x, rect.top() + RULER)], egui::Stroke::new(1.0, ink.gamma_multiply(0.5)));
            painter.text(egui::pos2(x + 2.0, rect.top() + 1.0), egui::Align2::LEFT_TOP, format!("{second}"), egui::FontId::proportional(9.0), ink.gamma_multiply(0.6));
        }
        let diamond = |centre: egui::Pos2, picked: bool| {
            let r = 4.5;
            let points = vec![centre + egui::vec2(0.0, -r), centre + egui::vec2(r, 0.0), centre + egui::vec2(0.0, r), centre + egui::vec2(-r, 0.0)];
            let fill = if picked { egui::Color32::from_rgb(255, 190, 60) } else { egui::Color32::from_rgb(120, 170, 235) };
            painter.add(egui::Shape::convex_polygon(points, fill, egui::Stroke::new(1.0, ink)));
        };
        if let Some(target) = selected {
            for (row, (channel, name)) in channels.iter().enumerate() {
                let y = row_y(row);
                painter.line_segment([egui::pos2(rect.left() + PAD, y), egui::pos2(rect.right() - PAD, y)], egui::Stroke::new(1.0, ink.gamma_multiply(0.15)));
                painter.text(egui::pos2(rect.left() + PAD, y - ROW * 0.5), egui::Align2::LEFT_TOP, *name, egui::FontId::proportional(8.0), ink.gamma_multiply(0.5));
                if let Some(track) = anim.track(target, *channel) {
                    for (index, key) in track.keys.iter().enumerate() {
                        diamond(egui::pos2(x_of(key.time), y), anim.selected == Some(KeyRef { target, channel: *channel, index }));
                    }
                }
            }
        }
        let head = x_of(anim.time.clamp(0.0, anim.duration));
        painter.line_segment([egui::pos2(head, rect.top()), egui::pos2(head, rect.bottom())], egui::Stroke::new(1.5, egui::Color32::from_rgb(235, 80, 80)));
        if let Some(pos) = response.interact_pointer_pos() {
            if response.clicked() {
                let hit = selected.and_then(|target| {
                    channels.iter().enumerate().find_map(|(row, (channel, _))| {
                        let track = anim.track(target, *channel)?;
                        let y = row_y(row);
                        track.keys.iter().position(|key| (x_of(key.time) - pos.x).abs() <= 6.0 && (y - pos.y).abs() <= ROW * 0.5).map(|index| KeyRef { target, channel: *channel, index })
                    })
                });
                match hit {
                    Some(key) => actions.push(Action::AnimSelectKey(Some(key))),
                    None => actions.push(Action::AnimSetTime(time_of(pos.x))),
                }
            } else if response.dragged() {
                actions.push(Action::AnimSetTime(time_of(pos.x)));
            }
        }
        if let Some(target) = selected {
            let ortho = matches!(target, Target::Camera(id) if view.cameras.iter().any(|camera| camera.id == id && camera.mode == CameraMode::Orthographic));
            // An orthographic camera has no focal length to key (a track it already has is still shown).
            let keyable: Vec<(Channel, &str)> = channels.iter().copied().filter(|(channel, _)| !(ortho && *channel == Channel::Focal)).collect();
            let label = match target {
                Target::Camera(id) => view.cameras.iter().find(|camera| camera.id == id).map_or("Camera", |camera| camera.label()),
                Target::Light(id) => view.lights.iter().find(|light| light.id == id).map_or("Light", |light| light.label()),
                Target::Object(id) => view.rows.iter().find(|row| row.id == id).map_or("Object", |row| if row.name.is_empty() { row.primitive.label() } else { row.name.as_str() }),
            };
            ui.weak(format!("Animating: {label}"));
            ui.horizontal_wrapped(|ui| {
                ui.label("Key at playhead:");
                for (channel, name) in keyable.iter().copied() {
                    if ui.button(name).on_hover_text("Add a keyframe for this value at the playhead (or update the one there)").clicked() {
                        actions.push(Action::AnimAddKeys(vec![channel]));
                    }
                }
                if ui.button("All").on_hover_text("Key every value above").clicked() {
                    actions.push(Action::AnimAddKeys(keyable.iter().map(|(channel, _)| *channel).collect()));
                }
            });
            // Stage 7B: how each keyed channel moves between its keyframes.
            for (channel, name) in channels.iter().copied() {
                let Some(track) = anim.track(target, channel) else {
                    continue;
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{name}:"));
                    for interp in Interp::ALL {
                        if ui.selectable_label(track.interp == interp, interp.label()).clicked() && track.interp != interp {
                            actions.push(Action::AnimSetInterp(channel, interp));
                        }
                    }
                });
            }
        } else {
            ui.weak("Select an object, a light or a camera to add keyframes.");
        }
        if let Some(key) = anim.selected
            && let Some(frame) = anim.key(key)
        {
            ui.horizontal(|ui| {
                if key.channel == Channel::Color {
                    // A small swatch of the colour the keyframe holds.
                    let [red, green, blue] = frame.value.map(|part| part.round().clamp(0.0, 255.0) as u8);
                    ui.label(egui::RichText::new("\u{25a0}").color(egui::Color32::from_rgb(red, green, blue)));
                }
                ui.weak(key_text(key.channel, frame.time, frame.value));
                if ui.button("Delete key").clicked() {
                    actions.push(Action::AnimDeleteKey);
                }
            });
        }
    });
    if anim.playing {
        actions.push(Action::AnimTick(ui.input(|input| input.stable_dt)));
        ui.ctx().request_repaint();
    }
}

/// The Lights part of Hierarchy & Scene: the buttons that add a light, one row per light and the selected light's editor.
/// The changes it asks for are pushed to `actions` and run by the caller.
fn lights_section(ui: &mut egui::Ui, view: &crate::scene3d::Outline, actions: &mut Vec<crate::scene3d::Action>) {
    use crate::scene3d::{Action, INTENSITY_MAX, LightKind, RANGE_MAX, RANGE_MIN, SPOT_ANGLE_MAX, SPOT_ANGLE_MIN};
    ui.separator();
    ui.label("Lights");
    ui.horizontal(|ui| {
        for kind in LightKind::ALL {
            if ui.button(format!("+ {}", kind.short())).on_hover_text(format!("Add a {}", kind.label().to_lowercase())).clicked() {
                actions.push(Action::AddLight(kind));
            }
        }
    });
    if view.lights.is_empty() {
        ui.weak("No lights yet: the scene is lit by the default sun. Adding a light replaces it.");
    }
    egui::ScrollArea::vertical().id_salt("labsgraphics.motion.light_rows").max_height(110.0).show(ui, |ui| {
        for light in &view.lights {
            ui.horizontal(|ui| {
                let mut on = light.visible;
                if ui.checkbox(&mut on, "").on_hover_text("Turn this light on or off").changed() {
                    actions.push(Action::ShowLight(light.id, on));
                }
                if ui.selectable_label(view.selected_light == Some(light.id), light.label()).clicked() {
                    actions.push(Action::SelectLight(Some(light.id)));
                }
                ui.weak(light.kind.short());
            });
        }
    });
    let Some(light) = view.selected_light.and_then(|id| view.lights.iter().find(|light| light.id == id)) else {
        return;
    };
    ui.separator();
    ui.label("Name");
    let mut name = light.name.clone();
    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).hint_text(light.kind.label())).changed() {
        actions.push(Action::RenameLight(light.id, name));
    }
    ui.weak(format!("{}  ·  ID {}", light.kind.label(), light.id));
    let mut props = light.props();
    let mut edited = false;
    if light.kind != LightKind::Directional {
        ui.label("Position");
        ui.horizontal(|ui| {
            for (value, axis) in props.position.iter_mut().zip(["X", "Y", "Z"]) {
                ui.label(axis);
                edited |= ui.add(egui::DragValue::new(value).speed(0.05).fixed_decimals(2)).changed();
            }
        });
    }
    if light.kind != LightKind::Point {
        ui.label("Direction (rotation from straight down)");
        ui.horizontal(|ui| {
            for (value, axis) in props.rotation.iter_mut().zip(["X", "Y", "Z"]) {
                ui.label(axis);
                edited |= ui.add(egui::DragValue::new(value).speed(0.5).fixed_decimals(1).suffix("°")).changed();
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label("Colour");
        edited |= ui.color_edit_button_srgb(&mut props.color).changed();
    });
    edited |= ui.add(egui::Slider::new(&mut props.intensity, 0.0..=INTENSITY_MAX).text("Intensity")).on_hover_text("1 is the strength of the default sun").changed();
    if light.kind != LightKind::Directional {
        edited |= ui.add(egui::Slider::new(&mut props.range, RANGE_MIN..=RANGE_MAX).logarithmic(true).text("Range").suffix(" units")).on_hover_text("How far the light reaches; it fades out to nothing there").changed();
    }
    if light.kind == LightKind::Spot {
        edited |= ui.add(egui::Slider::new(&mut props.spot_angle, SPOT_ANGLE_MIN..=SPOT_ANGLE_MAX).text("Spot angle").suffix("°")).on_hover_text("The width of the cone").changed();
    }
    if edited {
        actions.push(Action::EditLight(light.id, props));
    }
    let mut casts = light.casts_shadow;
    if ui.checkbox(&mut casts, "Casts shadows").on_hover_text("Whether this light throws shadows (Environment & Lighting must have shadows on)").changed() {
        actions.push(Action::SetShadowFlag(crate::scene3d::FlagTarget::LightCasts(light.id), casts));
    }
    ui.horizontal(|ui| {
        if ui.button(if light.visible { "Turn off" } else { "Turn on" }).clicked() {
            actions.push(Action::ShowLight(light.id, !light.visible));
        }
        if ui.button("Delete").clicked() {
            actions.push(Action::DeleteLight(light.id));
        }
    });
}

/// The Cameras part of Hierarchy & Scene: the buttons that add a camera, one row per camera, the selected camera's editor and
/// its preview (the scene seen through it, in the 16:9 frame). The changes it asks for are pushed to `actions`.
fn cameras_section(ui: &mut egui::Ui, ctx: &egui::Context, view: &crate::scene3d::Outline, actions: &mut Vec<crate::scene3d::Action>) {
    use crate::scene3d::{Action, CameraMode, FOCAL_MAX, FOCAL_MIN, ORTHO_SIZE_MAX, ORTHO_SIZE_MIN, paint_camera_preview};
    ui.separator();
    ui.label("Cameras");
    ui.horizontal(|ui| {
        for mode in CameraMode::ALL {
            if ui.button(format!("+ {}", mode.label())).on_hover_text(format!("Add a {} camera", mode.label().to_lowercase())).clicked() {
                actions.push(Action::AddCamera(mode));
            }
        }
    });
    if view.view_camera.is_some() && ui.button("Back to Scene View").on_hover_text("Stop looking through a camera").clicked() {
        actions.push(Action::ViewCamera(None));
    }
    if view.cameras.is_empty() {
        ui.weak("No cameras yet. Add one to look through it.");
    }
    egui::ScrollArea::vertical().id_salt("labsgraphics.motion.camera_rows").max_height(110.0).show(ui, |ui| {
        for camera in &view.cameras {
            ui.horizontal(|ui| {
                if ui.selectable_label(view.selected_camera == Some(camera.id), camera.label()).clicked() {
                    actions.push(Action::SelectCamera(Some(camera.id)));
                }
                ui.weak(camera.mode.label());
                if view.view_camera == Some(camera.id) {
                    ui.weak("· viewing");
                }
            });
        }
    });
    let Some(camera) = view.selected_camera.and_then(|id| view.cameras.iter().find(|camera| camera.id == id)) else {
        return;
    };
    ui.separator();
    ui.label("Name");
    let mut name = camera.name.clone();
    if ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).hint_text("Camera")).changed() {
        actions.push(Action::RenameCamera(camera.id, name));
    }
    ui.weak(format!("{} camera  ·  ID {}", camera.mode.label(), camera.id));
    let mut mode = camera.mode;
    ui.horizontal(|ui| {
        for choice in CameraMode::ALL {
            ui.selectable_value(&mut mode, choice, choice.label());
        }
    });
    if mode != camera.mode {
        actions.push(Action::SetCameraMode(camera.id, mode));
    }
    let mut props = camera.props();
    let mut edited = false;
    ui.label("Position");
    ui.horizontal(|ui| {
        for (value, axis) in props.position.iter_mut().zip(["X", "Y", "Z"]) {
            ui.label(axis);
            edited |= ui.add(egui::DragValue::new(value).speed(0.05).fixed_decimals(2)).changed();
        }
    });
    ui.label("Rotation (it looks along -Z, turned by these)");
    ui.horizontal(|ui| {
        for (value, axis) in props.rotation.iter_mut().zip(["X", "Y", "Z"]) {
            ui.label(axis);
            edited |= ui.add(egui::DragValue::new(value).speed(0.5).fixed_decimals(1).suffix("°")).changed();
        }
    });
    match camera.mode {
        CameraMode::Perspective => {
            edited |= ui.add(egui::Slider::new(&mut props.focal_length, FOCAL_MIN..=FOCAL_MAX).logarithmic(true).text("Focal length").suffix(" mm")).on_hover_text("A longer lens sees a narrower view").changed();
            ui.weak(format!("Field of view {:.0}° (up and down)", 2.0 * (12.0 / camera.focal_length).atan().to_degrees()));
        }
        CameraMode::Orthographic => {
            edited |= ui.add(egui::Slider::new(&mut props.ortho_size, ORTHO_SIZE_MIN..=ORTHO_SIZE_MAX).logarithmic(true).text("Size").suffix(" units")).on_hover_text("How many scene units fit the height of the frame").changed();
        }
    }
    if edited {
        actions.push(Action::EditCamera(camera.id, props));
    }
    let width = ui.available_width().clamp(80.0, 260.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, width * 9.0 / 16.0), egui::Sense::hover());
    paint_camera_preview(ctx, &ui.painter_at(rect), rect, camera.id);
    ui.horizontal(|ui| {
        let viewing = view.view_camera == Some(camera.id);
        if ui.add_enabled(!viewing, egui::Button::new("View Through Camera")).on_hover_text("Make the viewport look through this camera").clicked() {
            actions.push(Action::ViewCamera(Some(camera.id)));
        }
        if ui.button("Delete").clicked() {
            actions.push(Action::DeleteCamera(camera.id));
        }
    });
}

/// Environment & Lighting: the viewport's background (a colour, or a gradient from a top colour to a bottom one), the
/// brightness the scene is lit with, the ground plane and the grid (shown or hidden, how far out it goes and how far apart
/// its lines are). Stage 5D adds Shadows (on/off, intensity, softness, and whether the ground plane takes them) and
/// Reflections (on/off, intensity). Every change shows in the viewport at once and is saved with the scene. The sun and the
/// camera are not settings yet; lights are added and edited in Hierarchy & Scene. As in the other panels, the interface is drawn from a copy and the change it asks for runs afterwards.
pub(super) fn environment(_: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    use crate::scene3d::{Action, BRIGHTNESS_MAX, BackgroundMode, Environment, GRID_EXTENT_MAX, GRID_EXTENT_MIN, GRID_SPACING_MAX, GRID_SPACING_MIN, apply, outline};
    let ctx = ui.ctx().clone();
    let view = outline(&ctx);
    let current = view.environment;
    let light_on = view.lights.iter().any(|light| light.visible);
    let mut environment = current;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.label("Background");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut environment.background, BackgroundMode::Solid, "Solid");
            ui.selectable_value(&mut environment.background, BackgroundMode::Gradient, "Gradient");
        });
        match environment.background {
            BackgroundMode::Solid => {
                ui.horizontal(|ui| {
                    ui.label("Colour");
                    ui.color_edit_button_srgb(&mut environment.color);
                });
            }
            BackgroundMode::Gradient => {
                ui.horizontal(|ui| {
                    ui.label("Top");
                    ui.color_edit_button_srgb(&mut environment.gradient_top);
                    ui.label("Bottom");
                    ui.color_edit_button_srgb(&mut environment.gradient_bottom);
                });
            }
        }
        ui.separator();
        ui.add(egui::Slider::new(&mut environment.brightness, 0.0..=BRIGHTNESS_MAX).text("Brightness")).on_hover_text("How brightly the objects and the ground are lit; 1 is the normal light");
        ui.separator();
        ui.horizontal(|ui| {
            ui.checkbox(&mut environment.ground_visible, "Ground plane");
            if environment.ground_visible {
                ui.color_edit_button_srgb(&mut environment.ground_color);
            }
        });
        ui.checkbox(&mut environment.grid_visible, "Grid");
        ui.add_enabled_ui(environment.grid_visible || environment.ground_visible, |ui| {
            ui.add(egui::Slider::new(&mut environment.grid_extent, GRID_EXTENT_MIN..=GRID_EXTENT_MAX).text("Size").suffix(" units")).on_hover_text("How far the grid and the ground go from the middle, each way");
        });
        ui.add_enabled_ui(environment.grid_visible, |ui| {
            ui.add(egui::Slider::new(&mut environment.grid_spacing, GRID_SPACING_MIN..=GRID_SPACING_MAX).logarithmic(true).text("Line spacing").suffix(" units")).on_hover_text("The distance between grid lines");
        });
        ui.separator();
        ui.label("Shadows");
        ui.checkbox(&mut environment.shadows, "Cast shadows").on_hover_text("The scene's lights throw shadows: on the ground plane, and on the faces of the objects");
        ui.add_enabled_ui(environment.shadows, |ui| {
            ui.add(egui::Slider::new(&mut environment.shadow_intensity, 0.0..=1.0).text("Intensity")).on_hover_text("How dark a shadow is; 1 takes all of that light away");
            ui.add(egui::Slider::new(&mut environment.shadow_softness, 0.0..=1.0).text("Softness")).on_hover_text("How soft the edge of a shadow is; 0 is a hard edge. The bigger the light seems, the softer");
            ui.add_enabled(environment.ground_visible, egui::Checkbox::new(&mut environment.ground_shadows, "Ground shadows")).on_hover_text("Show the objects' shadows on the ground plane (the ground plane has to be shown)");
        });
        ui.add_enabled(environment.shadows, egui::Checkbox::new(&mut environment.sun_shadows, "Default sun casts shadows")).on_hover_text("The light a scene has while it has no lights also throws shadows");
        if environment.shadows && !light_on && !environment.sun_shadows {
            ui.weak("No light is on: add one in Hierarchy & Scene, or let the default sun cast shadows.");
        } else if environment.shadows && !environment.ground_visible {
            ui.weak("Turn the Ground plane on to see shadows on the ground.");
        }
        ui.separator();
        ui.label("Reflections");
        ui.checkbox(&mut environment.reflections, "Environment reflections").on_hover_text("Metallic and smooth surfaces reflect the background and the ground colours");
        ui.add_enabled_ui(environment.reflections, |ui| {
            ui.add(egui::Slider::new(&mut environment.reflection_intensity, 0.0..=1.0).text("Intensity")).on_hover_text("How much of the environment a reflective surface shows");
        });
        if environment.reflections {
            ui.weak("Only materials that are metallic or smooth (low roughness) reflect, and not ones with an image texture. Other objects are reflected in them too.");
        }
        ui.separator();
        if ui.add_enabled(environment != Environment::default(), egui::Button::new("Reset environment")).clicked() {
            environment = Environment::default();
        }
        ui.weak("Lights are added and edited in Hierarchy & Scene.");
    });
    if environment != current {
        apply(&ctx, Action::EditEnvironment(environment));
    }
    // The pointer is up: the next change is a step of Undo and Redo of its own (a slider drag is one step).
    if ctx.input(|input| input.pointer.any_released()) {
        apply(&ctx, Action::EndMaterialRun);
    }
}

/// 3D Materials & Textures: the scene's materials, one row each (a click selects), New Material and Delete, and under
/// them the selected material's name, colour, metallic, roughness and opacity with a preview, and the assignment to the
/// selected object. Under the materials sits the texture library (Import Texture, thumbnails, Delete) and, for the
/// selected material, its texture and the scale, offset and rotation it sits on the surface with. As in Hierarchy & Scene,
/// the interface is drawn from a copy of the scene and the changes it asks for run afterwards.
pub(super) fn materials(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    use crate::scene3d::{Action, MaterialProps, apply, outline, paint_material_preview, texture_ids};
    let ctx = ui.ctx().clone();
    let view = outline(&ctx);
    let textures = texture_ids(&ctx, &view.textures);
    let mut actions: Vec<Action> = Vec::new();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.button("New Material").clicked() {
                actions.push(Action::NewMaterial);
            }
            if ui.add_enabled(view.selected_material.is_some(), egui::Button::new("Duplicate")).on_hover_text("Make a copy of the selected material, with its texture and texture coordinates").clicked()
                && let Some(id) = view.selected_material
            {
                actions.push(Action::DuplicateMaterial(id));
            }
            let material_uses = view.selected_material.map_or(0, |id| view.rows.iter().filter(|row| row.material == Some(id)).count());
            let material_key = format!("m{}", view.selected_material.unwrap_or(0));
            let label = delete_label(&ctx, &material_key, material_uses);
            if ui.add_enabled(view.selected_material.is_some(), egui::Button::new(label)).on_hover_text("Delete the selected material; objects that have it go back to their own colour. A material in use asks for a second click.").clicked()
                && let Some(id) = view.selected_material
                && delete_confirmed(&ctx, &material_key, material_uses)
            {
                actions.push(Action::DeleteMaterial(id));
            }
        });
        ui.horizontal(|ui| {
            if ui.add_enabled(!view.materials.is_empty() || !view.textures.is_empty(), egui::Button::new("Export Library…")).on_hover_text("Save the materials and textures to a file").clicked() {
                export_library_dialog(app);
            }
            if ui.button("Import Library…").on_hover_text("Add the materials and textures of a library file to this scene").clicked() {
                import_library_dialog(app);
            }
        });
        if view.materials.is_empty() {
            waiting(ui, "No materials yet. New Material makes one.");
        }
        egui::ScrollArea::vertical().id_salt("labsgraphics.motion.material_list").max_height(110.0).show(ui, |ui| {
            for material in &view.materials {
                ui.horizontal(|ui| {
                    let [r, g, b] = material.color;
                    let (swatch, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    ui.painter().rect_filled(swatch, 2.0, egui::Color32::from_rgb(r, g, b));
                    if ui.selectable_label(view.selected_material == Some(material.id), material.label()).clicked() {
                        actions.push(Action::SelectMaterial(Some(material.id)));
                    }
                    let uses = view.rows.iter().filter(|row| row.material == Some(material.id)).count();
                    if uses > 0 {
                        ui.weak(format!("· {uses}"));
                    }
                });
            }
        });
        if let Some(material) = view.selected_material.and_then(|id| view.materials.iter().find(|material| material.id == id)) {
            ui.separator();
            ui.label("Name");
            let mut name = material.name.clone();
            if ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY)).changed() {
                actions.push(Action::RenameMaterial(material.id, name));
            }
            let mut props = MaterialProps { color: material.color, metallic: material.metallic, roughness: material.roughness, opacity: material.opacity };
            let mut edited = false;
            ui.horizontal(|ui| {
                ui.label("Base colour");
                edited |= ui.color_edit_button_srgb(&mut props.color).changed();
            });
            edited |= ui.add(egui::Slider::new(&mut props.metallic, 0.0..=1.0).text("Metallic")).changed();
            edited |= ui.add(egui::Slider::new(&mut props.roughness, 0.0..=1.0).text("Roughness")).changed();
            edited |= ui.add(egui::Slider::new(&mut props.opacity, 0.0..=1.0).text("Opacity")).on_hover_text("1 is solid, 0 is invisible").changed();
            if edited {
                actions.push(Action::EditMaterial(material.id, props));
            }
            let side = ui.available_width().clamp(60.0, 140.0);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
            paint_material_preview(&ui.painter_at(rect), rect, material, &textures);
            let users = view.rows.iter().filter(|row| row.material == Some(material.id)).count();
            ui.weak(format!("Used by {users} object{}", if users == 1 { "" } else { "s" }));
            match view.selected.and_then(|id| view.rows.iter().find(|row| row.id == id)) {
                Some(row) => {
                    let assigned = row.material == Some(material.id);
                    let name = if row.name.is_empty() { row.primitive.label() } else { row.name.as_str() };
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!assigned, egui::Button::new(format!("Assign to {name}"))).clicked() {
                            actions.push(Action::AssignMaterial(row.id, Some(material.id)));
                        }
                        if ui.add_enabled(row.material.is_some(), egui::Button::new("Remove")).on_hover_text("Take the material off the selected object").clicked() {
                            actions.push(Action::AssignMaterial(row.id, None));
                        }
                    });
                    if ui.add_enabled(users < view.rows.len(), egui::Button::new("Assign to all objects")).on_hover_text("Give every object in the scene this material (one Undo step)").clicked() {
                        actions.push(Action::AssignMaterialToAll(material.id));
                    }
                }
                None => {
                    ui.weak("Select an object in the viewport to assign this material to it.");
                    if ui.add_enabled(users < view.rows.len(), egui::Button::new("Assign to all objects")).on_hover_text("Give every object in the scene this material (one Undo step)").clicked() {
                        actions.push(Action::AssignMaterialToAll(material.id));
                    }
                }
            }
            choose_objects(ui, &ctx, &view, material.id, &mut actions);
        }
        ui.separator();
        texture_library(app, ui, &view, &textures, &mut actions);
    });
    // With the pointer up a slider drag or a colour pick is over: the next change is an Undo step of its own.
    if !ui.input(|input| input.pointer.any_down()) {
        actions.push(Action::EndMaterialRun);
    }
    for action in actions {
        apply(&ctx, action);
    }
}

/// The objects with a check box each, and Assign to the ones checked: the material goes to several objects at once (one
/// Undo step). Which are checked is kept for the session in the context, not in the scene.
fn choose_objects(ui: &mut egui::Ui, ctx: &egui::Context, view: &crate::scene3d::Outline, material: u64, actions: &mut Vec<crate::scene3d::Action>) {
    use crate::scene3d::Action;
    let key = egui::Id::new("labsgraphics.motion.chosen_objects");
    let mut chosen: Vec<u64> = ctx.data(|data| data.get_temp::<Vec<u64>>(key)).unwrap_or_default();
    chosen.retain(|id| view.rows.iter().any(|row| row.id == *id));
    egui::CollapsingHeader::new("Choose objects").id_salt("labsgraphics.motion.choose_objects").show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("labsgraphics.motion.choose_list").max_height(90.0).show(ui, |ui| {
            for row in &view.rows {
                let mut on = chosen.contains(&row.id);
                let name = if row.name.is_empty() { row.primitive.label() } else { row.name.as_str() };
                if ui.checkbox(&mut on, name).changed() {
                    if on {
                        chosen.push(row.id);
                    } else {
                        chosen.retain(|id| *id != row.id);
                    }
                }
            }
        });
        if ui.add_enabled(!chosen.is_empty(), egui::Button::new(format!("Assign to {} chosen", chosen.len()))).clicked() {
            actions.push(Action::AssignMaterialToMany(chosen.clone(), material));
        }
    });
    ctx.data_mut(|data| data.insert_temp(key, chosen));
}

/// Asks where to save and writes the materials and textures there as a library file. A failure goes to the status line.
fn export_library_dialog(app: &mut LabsGraphicsApp) {
    let ctx = app.ctx().clone();
    let Some(text) = crate::scene3d::library_text(&ctx) else {
        app.ui.status = "There are no materials or textures to export.".to_owned();
        app.ui.status_error = true;
        return;
    };
    let started = app.pick_save("materials.json", move |_, path| {
        std::fs::write(&path, text.as_bytes()).map_err(|why| format!("{path}: {why}"))?;
        Ok(serde_json::json!({ "path": path }))
    });
    if let Err(message) = started {
        app.ui.status = message;
        app.ui.status_error = true;
    }
}

/// The largest library file that is read.
const LIBRARY_FILE_LIMIT: usize = 64 * 1024 * 1024;

/// Asks for a library file and adds its materials and textures to the scene. A file that cannot be used is reported on
/// the status line.
fn import_library_dialog(app: &mut LabsGraphicsApp) {
    let started = app.pick_file_bytes_filtered(&["json"], |app, name, bytes| {
        if bytes.len() > LIBRARY_FILE_LIMIT {
            return Err(format!("{name}: the file is larger than {} MB", LIBRARY_FILE_LIMIT / (1024 * 1024)));
        }
        let text = std::str::from_utf8(&bytes).map_err(|_| format!("{name}: this is not a material library file"))?;
        let ctx = app.ctx().clone();
        let count = crate::scene3d::import_library_text(&ctx, text).map_err(|why| format!("{name}: {why}"))?;
        Ok(serde_json::json!({ "materials": count }))
    });
    if let Err(message) = started {
        app.ui.status = message;
        app.ui.status_error = true;
    }
}

/// The label of a Delete button: "Delete", or "Confirm delete" when the thing is in use and the first click was made.
fn delete_label(ctx: &egui::Context, key: &str, uses: usize) -> &'static str {
    if uses > 0 && confirm_pending(ctx, key) { "Confirm delete" } else { "Delete" }
}

/// How long the first click of a Delete stays waiting for the second, in seconds.
const CONFIRM_SECONDS: f64 = 4.0;

/// Whether the first click on the Delete of `key` was made less than [`CONFIRM_SECONDS`] ago.
fn confirm_pending(ctx: &egui::Context, key: &str) -> bool {
    let now = ctx.input(|input| input.time);
    ctx.data(|data| data.get_temp::<(String, f64)>(confirm_id())).is_some_and(|(own, at)| own == key && now - at < CONFIRM_SECONDS)
}

/// Whether a click on a Delete button deletes now: at once for a thing nothing uses, else only the second click in a row
/// on the same thing within a few seconds (the first one is remembered and the label changes).
fn delete_confirmed(ctx: &egui::Context, key: &str, uses: usize) -> bool {
    if uses == 0 || confirm_pending(ctx, key) {
        ctx.data_mut(|data| data.remove::<(String, f64)>(confirm_id()));
        return true;
    }
    let now = ctx.input(|input| input.time);
    ctx.data_mut(|data| data.insert_temp(confirm_id(), (key.to_owned(), now)));
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(CONFIRM_SECONDS));
    false
}

fn confirm_id() -> egui::Id {
    egui::Id::new("labsgraphics.motion.confirm_delete")
}

/// The texture library: Import Texture and Delete, one row per texture (thumbnail, name, size; a click selects), and,
/// for the selected material, the texture it has, Use/Remove and the texture coordinates.
fn texture_library(app: &mut LabsGraphicsApp, ui: &mut egui::Ui, view: &crate::scene3d::Outline, textures: &std::collections::HashMap<u64, egui::TextureId>, actions: &mut Vec<crate::scene3d::Action>) {
    use crate::scene3d::Action;
    ui.label("Textures");
    ui.horizontal(|ui| {
        if ui.button("Import Texture…").on_hover_text("Add a PNG, JPG or JPEG image to the texture library").clicked() {
            import_texture_dialog(app);
        }
        let ctx = ui.ctx().clone();
        let texture_uses = view.selected_texture.map_or(0, |id| view.materials.iter().filter(|material| material.texture == Some(id)).count());
        let texture_key = format!("t{}", view.selected_texture.unwrap_or(0));
        let label = delete_label(&ctx, &texture_key, texture_uses);
        if ui.add_enabled(view.selected_texture.is_some(), egui::Button::new(label)).on_hover_text("Delete the selected texture; materials that have it go back to their plain colour. A texture in use asks for a second click.").clicked()
            && let Some(id) = view.selected_texture
            && delete_confirmed(&ctx, &texture_key, texture_uses)
        {
            actions.push(Action::DeleteTexture(id));
        }
        let held: usize = view.textures.iter().map(|texture| texture.image.png.len()).sum();
        let own_size = view.selected_texture.and_then(|id| view.textures.iter().find(|texture| texture.id == id)).map_or(0, |texture| texture.image.png.len());
        let room = view.textures.len() < crate::scene3d::TEXTURE_LIMIT && held + own_size <= crate::scene3d::TEXTURE_BYTES_LIMIT;
        if ui.add_enabled(view.selected_texture.is_some() && room, egui::Button::new("Duplicate")).on_hover_text("Make a copy of the selected texture (not when the library is full or over its size limit)").clicked()
            && let Some(id) = view.selected_texture
        {
            actions.push(Action::DuplicateTexture(id));
        }
    });
    if let Some(texture) = view.selected_texture.and_then(|id| view.textures.iter().find(|texture| texture.id == id)) {
        let mut name = texture.image.name.clone();
        if ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY).hint_text("Texture name")).changed() {
            actions.push(Action::RenameTexture(texture.id, name));
        }
    }
    if view.textures.is_empty() {
        waiting(ui, "No textures yet. Import Texture adds a PNG or JPEG image.");
    }
    egui::ScrollArea::vertical().id_salt("labsgraphics.motion.texture_list").max_height(120.0).show(ui, |ui| {
        for texture in &view.textures {
            ui.horizontal(|ui| {
                let (thumb, _) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                match textures.get(&texture.id) {
                    Some(id) => {
                            ui.painter().image(*id, thumb, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                        }
                    None => {
                            ui.painter().rect_filled(thumb, 2.0, egui::Color32::from_gray(60));
                        }
                }
                if ui.selectable_label(view.selected_texture == Some(texture.id), texture.label()).on_hover_text(format!("{} × {} px", texture.image.width, texture.image.height)).clicked() {
                    actions.push(Action::SelectTexture(Some(texture.id)));
                }
                let uses = view.materials.iter().filter(|material| material.texture == Some(texture.id)).count();
                if uses > 0 {
                    ui.weak(format!("· {uses} material{}", if uses == 1 { "" } else { "s" }));
                }
            });
        }
    });
    if let Some(material) = view.selected_material.and_then(|id| view.materials.iter().find(|material| material.id == id)) {
        material_texture(ui, view, material, actions);
    }
}

/// The selected material's texture (Use selected texture, Remove) and, with one, its texture coordinates.
fn material_texture(ui: &mut egui::Ui, view: &crate::scene3d::Outline, material: &crate::scene3d::Material, actions: &mut Vec<crate::scene3d::Action>) {
    use crate::scene3d::{Action, UV_OFFSET_LIMIT, UV_ROTATION_LIMIT, UV_SCALE_MAX, UV_SCALE_MIN, UvProps};
    let own = material.texture.and_then(|id| view.textures.iter().find(|texture| texture.id == id));
    ui.add_space(4.0);
    ui.weak(format!("Texture on {}: {}", material.label(), own.map_or("none", |texture| texture.label())));
    ui.horizontal(|ui| {
        let chosen = view.selected_texture.filter(|id| material.texture != Some(*id));
        if ui.add_enabled(chosen.is_some(), egui::Button::new("Use selected texture")).on_hover_text("Give the selected material the selected texture; its colour tints the image").clicked() {
            actions.push(Action::SetMaterialTexture(material.id, chosen));
        }
        if ui.add_enabled(material.texture.is_some(), egui::Button::new("Remove")).on_hover_text("Take the texture off the selected material").clicked() {
            actions.push(Action::SetMaterialTexture(material.id, None));
        }
    });
    if own.is_none() {
        return;
    }
    let mut uv = material.uv();
    let mut edited = false;
    ui.label("Scale (repeats)");
    ui.horizontal(|ui| {
        for (value, axis) in uv.scale.iter_mut().zip(["X", "Y"]) {
            ui.label(axis);
            edited |= ui.add(egui::DragValue::new(value).speed(0.01).fixed_decimals(2).range(UV_SCALE_MIN..=UV_SCALE_MAX)).changed();
        }
    });
    ui.label("Position");
    ui.horizontal(|ui| {
        for (value, axis) in uv.offset.iter_mut().zip(["X", "Y"]) {
            ui.label(axis);
            edited |= ui.add(egui::DragValue::new(value).speed(0.005).fixed_decimals(3).range(-UV_OFFSET_LIMIT..=UV_OFFSET_LIMIT)).changed();
        }
    });
    ui.label("Rotation");
    edited |= ui.add(egui::DragValue::new(&mut uv.rotation).speed(0.5).fixed_decimals(1).suffix("°").range(-UV_ROTATION_LIMIT..=UV_ROTATION_LIMIT)).changed();
    if ui.add_enabled(material.uv() != UvProps::default(), egui::Button::new("Reset coordinates")).clicked() {
        uv = UvProps::default();
        edited = true;
    }
    if edited {
        actions.push(Action::EditUv(material.id, uv));
    }
}

/// Asks for an image file and imports it into the texture library. A file that cannot be used, or a full library, is
/// reported on the status line, as for any file command.
fn import_texture_dialog(app: &mut LabsGraphicsApp) {
    let started = app.pick_file_bytes_filtered(&["png", "jpg", "jpeg"], |app, name, bytes| {
        let image = crate::scene3d::decode_texture(&name, &bytes)?;
        let ctx = app.ctx().clone();
        let id = crate::scene3d::import_texture(&ctx, image)?;
        Ok(serde_json::json!({ "texture": id }))
    });
    if let Err(message) = started {
        app.ui.status = message;
        app.ui.status_error = true;
    }
}

/// The font families the text engine knows (installed, bundled and imported), kept between frames and read again when the font
/// database changes. Empty while the installed fonts are still being scanned.
fn font_families(ctx: &egui::Context) -> std::sync::Arc<Vec<String>> {
    // Fonts that came back with a saved scene are put in the text engine first, so that they are in the list.
    crate::scene3d::prepare_fonts();
    let id = egui::Id::new("labsgraphics.motion.font_families");
    let generation = labsgraphics_text::fonts::shared_generation();
    if let Some((seen, families)) = ctx.data(|data| data.get_temp::<(u64, std::sync::Arc<Vec<String>>)>(id))
        && seen == generation
    {
        return families;
    }
    let Some(engine) = labsgraphics_text::try_shared() else {
        // The installed fonts are still being read: look again soon, so that the list fills in by itself.
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        return std::sync::Arc::new(Vec::new());
    };
    let families = std::sync::Arc::new(engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fonts.families());
    ctx.data_mut(|data| data.insert_temp(id, (generation, families.clone())));
    families
}

/// Asks for a font file (TrueType, OpenType or a collection) and adds it to the text engine, so that it is in the font list
/// here and in the Type tool. The file is also kept with the saved scene (within limits), so 3D text set in it keeps its font in a
/// later session and on another machine. A file that is not a font is reported on the status line.
fn import_font_dialog(app: &mut LabsGraphicsApp) {
    let started = app.pick_file_bytes_filtered(&["ttf", "otf", "ttc", "otc"], |_, _, bytes| {
        let added = crate::scene3d::import_font(bytes);
        if added.is_empty() {
            return Err("That file holds no font that could be read.".to_owned());
        }
        Ok(serde_json::json!({ "fonts": added }))
    });
    if let Err(message) = started {
        app.ui.status = message;
        app.ui.status_error = true;
    }
}

/// Stage 6D: the quick edits under the text box (capitals, clear) and how much of the limits the text uses. Returns whether it changed.
fn text_quick_edits(ui: &mut egui::Ui, props: &mut crate::scene3d::TextProps) -> bool {
    use crate::scene3d::{TEXT_LIMIT, TEXT_LINES_MAX, TextCase};
    let mut edited = false;
    ui.horizontal_wrapped(|ui| {
        for (label, case, tip) in [("UPPER", TextCase::Upper, "Make every letter a capital"), ("lower", TextCase::Lower, "Make every letter small"), ("Title Case", TextCase::Title, "Capitalise the first letter of every word")] {
            if ui.button(label).on_hover_text(tip).clicked() {
                props.text = props.recased(case);
                edited = true;
            }
        }
        if ui.button("Clear").on_hover_text("Empty the text (Undo brings it back)").clicked() {
            props.text.clear();
            edited = true;
        }
    });
    ui.weak(format!("{}/{} characters, {}/{} lines", props.text.chars().count(), TEXT_LIMIT, props.text.lines().count().max(1), TEXT_LINES_MAX));
    edited
}

/// Stage 6D: one click sets the bevel's depth, width and segments (needs an extrusion depth). Returns whether it changed.
fn bevel_presets(ui: &mut egui::Ui, props: &mut crate::scene3d::TextProps, solid: bool) -> bool {
    let mut edited = false;
    ui.horizontal_wrapped(|ui| {
        for (label, depth, width, segments, tip) in [("Chamfer", 0.04_f32, 0.04_f32, 1_u32, "A straight cut edge"), ("Soft", 0.05, 0.05, 3, "A small rounded edge"), ("Round", 0.12, 0.12, 6, "A large, smooth, rounded edge")] {
            if ui.add_enabled(solid, egui::Button::new(label)).on_hover_text(tip).on_disabled_hover_text("Set the extrusion depth above 0 first").clicked() {
                props.bevel_depth = depth;
                props.bevel_width = width;
                props.bevel_segments = segments;
                edited = true;
            }
        }
        if ui.add_enabled(solid, egui::Button::new("No bevel")).on_hover_text("Sharp edges").clicked() {
            props.bevel_depth = 0.0;
            edited = true;
        }
    });
    edited
}

/// Stage 6D: the material of the text's front, back, side walls and bevel, and three shortcuts. Returns whether it changed.
fn part_materials(ui: &mut egui::Ui, object: u64, materials: &[crate::scene3d::Material], props: &mut crate::scene3d::TextProps) -> bool {
    use crate::scene3d::{TEXT_BEVEL_FLAT, TEXT_DEPTH_FLAT};
    let mut edited = false;
    ui.label("Part materials");
    ui.weak("Give the front, the back, the side walls and the bevel their own material (made in 3D Materials & Textures). Object material uses the material or colour the whole object has there. A flat text has a front and a back only.");
    let sides = props.depth >= TEXT_DEPTH_FLAT;
    let bevelled = props.bevel_depth >= TEXT_BEVEL_FLAT && props.bevel_width >= TEXT_BEVEL_FLAT;
    edited |= part_material(ui, object, "Front", materials, &mut props.front_material);
    edited |= part_material(ui, object, "Back", materials, &mut props.back_material);
    ui.add_enabled_ui(sides, |ui| {
        edited |= part_material(ui, object, "Sides", materials, &mut props.side_material);
    });
    ui.add_enabled_ui(sides && bevelled, |ui| {
        edited |= part_material(ui, object, "Bevel", materials, &mut props.bevel_material);
    });
    ui.weak(if !sides {
        "The sides and the bevel need an extrusion depth above 0."
    } else if !bevelled {
        "The bevel material shows once the text has a bevel."
    } else {
        "Every part has its own material; the object's material is used where one is not chosen."
    });
    ui.horizontal_wrapped(|ui| {
        if ui.button("Front to all").on_hover_text("Give the back, the sides and the bevel the front's material").clicked() {
            let front = props.front_material;
            props.set_all_materials(front);
            edited = true;
        }
        if ui.button("Swap front/back").clicked() {
            std::mem::swap(&mut props.front_material, &mut props.back_material);
            edited = true;
        }
        if ui.button("Object material for all").on_hover_text("Every part follows the object's material again").clicked() {
            props.set_all_materials(None);
            edited = true;
        }
    });
    edited
}

/// One part's material choice (Stage 6D): a list of the scene's materials with "Object material" (none) first. Returns whether it changed.
fn part_material(ui: &mut egui::Ui, object: u64, part: &str, materials: &[crate::scene3d::Material], choice: &mut Option<u64>) -> bool {
    let mut changed = false;
    let wanted = *choice;
    ui.horizontal(|ui| {
        ui.label(part);
        let shown = wanted.and_then(|id| materials.iter().find(|material| material.id == id)).map_or("Object material", |material| material.label());
        egui::ComboBox::from_id_salt(("labsgraphics.motion.text_part", object, part)).selected_text(shown).width(ui.available_width()).show_ui(ui, |ui| {
            changed |= ui.selectable_value(choice, None, "Object material").changed();
            for material in materials {
                changed |= ui.selectable_value(choice, Some(material.id), material.label()).changed();
            }
        });
    });
    changed
}

/// 3D Text & Mesh Properties: for a selected 3D text object (Stage 6A), its text, font, alignment and size. The text is flat unless an extrusion depth is set;
/// with one it can have a bevel (Stage 6C). Other effects come later. For any other object it says so.
pub(super) fn mesh_properties(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    use crate::scene3d::{Action, TEXT_BEVEL_DEPTH_MAX, TEXT_BEVEL_SEGMENTS_MAX, TEXT_BEVEL_SEGMENTS_MIN, TEXT_BEVEL_WIDTH_MAX, TEXT_LIMIT, TEXT_DEPTH_MAX, TEXT_LINE_HEIGHT_MAX, TEXT_LINE_HEIGHT_MIN, TEXT_SIZE_MAX, TEXT_SIZE_MIN, TEXT_TRACKING_MAX, TEXT_TRACKING_MIN, TextAlign, apply, outline};
    let ctx = ui.ctx().clone();
    let view = outline(&ctx);
    let Some(row) = view.selected.and_then(|id| view.rows.iter().find(|row| row.id == id)) else {
        waiting(ui, "Select a 3D text object in the viewport or the Hierarchy to edit it here.");
        return;
    };
    let Some(text) = row.text.as_ref() else {
        waiting(ui, "The selected object is not 3D text. Add Object > Text puts text in the scene.");
        return;
    };
    let mut props = text.clone();
    let mut edited = false;
    ui.label("Text");
    edited |= ui.add(egui::TextEdit::multiline(&mut props.text).desired_rows(3).desired_width(f32::INFINITY).char_limit(TEXT_LIMIT)).changed();
    edited |= text_quick_edits(ui, &mut props);
    ui.label("Font");
    let families = font_families(&ctx);
    let filter_id = egui::Id::new("labsgraphics.motion.font_filter");
    egui::ComboBox::from_id_salt(("labsgraphics.motion.text_font", row.id))
        .width(ui.available_width())
        .selected_text(if props.font.is_empty() { "Default" } else { props.font.as_str() })
        .show_ui(ui, |ui| {
            let mut filter: String = ui.data(|data| data.get_temp(filter_id)).unwrap_or_default();
            if ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Search fonts")).changed() {
                ui.data_mut(|data| data.insert_temp(filter_id, filter.clone()));
            }
            let needle = filter.to_lowercase();
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                if needle.is_empty() {
                    edited |= ui.selectable_value(&mut props.font, String::new(), "Default").changed();
                }
                for family in families.iter().filter(|family| needle.is_empty() || family.to_lowercase().contains(&needle)) {
                    edited |= ui.selectable_value(&mut props.font, family.clone(), family.as_str()).changed();
                }
            });
        });
    if families.is_empty() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.weak("Reading the installed fonts. The list fills in by itself; the default font is used until then.");
        });
    }
    if ui.button("Import Font…").on_hover_text("Add a TrueType or OpenType font file to the font list. It is saved with the scene.").clicked() {
        import_font_dialog(app);
    }
    let unsaved = crate::scene3d::unsaved_fonts();
    if unsaved > 0 {
        ui.weak(format!("{unsaved} imported font(s) are too large or too many to be saved with the scene: import them again in a later session."));
    }
    ui.label("Alignment");
    ui.horizontal(|ui| {
        for align in TextAlign::ALL {
            edited |= ui.selectable_value(&mut props.align, align, align.label()).changed();
        }
    });
    ui.label("Size");
    edited |= ui.add(egui::DragValue::new(&mut props.size).speed(0.01).fixed_decimals(2).range(TEXT_SIZE_MIN..=TEXT_SIZE_MAX)).on_hover_text("The height of the text's em, in scene units").changed();
    ui.horizontal(|ui| {
        edited |= ui.checkbox(&mut props.bold, "Bold").on_hover_text("The whole text in a bold weight, where the font has one").changed();
        edited |= ui.checkbox(&mut props.italic, "Italic").on_hover_text("The whole text in italics, where the font has them").changed();
    });
    ui.separator();
    ui.label("Extrusion depth");
    edited |= ui.add(egui::Slider::new(&mut props.depth, 0.0..=TEXT_DEPTH_MAX).fixed_decimals(2).text("units")).on_hover_text("How thick the text is, in scene units. 0 is flat. Changes show at once; the text keeps its selection, tools, material and place.").changed();
    ui.weak(if props.depth >= crate::scene3d::TEXT_DEPTH_FLAT { "The text is a solid with a front, a back and sides." } else { "The text is flat (depth 0)." });
    ui.separator();
    let solid = props.depth >= crate::scene3d::TEXT_DEPTH_FLAT;
    ui.add_enabled_ui(solid, |ui| {
        ui.label("Bevel depth");
        edited |= ui.add(egui::Slider::new(&mut props.bevel_depth, 0.0..=TEXT_BEVEL_DEPTH_MAX).fixed_decimals(3).text("units")).on_hover_text("How far down the sides the bevel reaches. 0 is no bevel (sharp edges). It is held to half the extrusion depth.").changed();
        ui.label("Bevel width");
        edited |= ui.add(egui::Slider::new(&mut props.bevel_width, 0.0..=TEXT_BEVEL_WIDTH_MAX).fixed_decimals(3).text("units")).on_hover_text("How far in from the letter's outline the bevel reaches across the front and back. On a stroke too thin for it, the bevel is narrower there.").changed();
        ui.label("Bevel segments");
        edited |= ui.add(egui::Slider::new(&mut props.bevel_segments, TEXT_BEVEL_SEGMENTS_MIN..=TEXT_BEVEL_SEGMENTS_MAX)).on_hover_text("The steps the bevel's profile is cut into. 1 is a straight chamfer; more make a rounder, smoother edge and more faces.").changed();
    });
    ui.weak(if !solid {
        "Set the extrusion depth above 0 to use the bevel."
    } else if props.bevel_depth < crate::scene3d::TEXT_BEVEL_FLAT || props.bevel_width < crate::scene3d::TEXT_BEVEL_FLAT {
        "No bevel: the edges are sharp. Give both the bevel depth and the bevel width a value to bevel them."
    } else if props.bevel_depth > props.depth / 2.0 {
        "The bevel depth is held to half the extrusion depth."
    } else {
        "The edges of the front and the back are bevelled."
    });
    edited |= bevel_presets(ui, &mut props, solid);
    ui.separator();
    edited |= part_materials(ui, row.id, &view.materials, &mut props);
    ui.separator();
    ui.label("Line height");
    edited |= ui.add(egui::DragValue::new(&mut props.line_height).speed(0.01).fixed_decimals(2).range(TEXT_LINE_HEIGHT_MIN..=TEXT_LINE_HEIGHT_MAX)).on_hover_text("The distance between lines, in ems").changed();
    ui.label("Letter spacing");
    edited |= ui.add(egui::DragValue::new(&mut props.tracking).speed(1.0).fixed_decimals(0).range(TEXT_TRACKING_MIN..=TEXT_TRACKING_MAX)).on_hover_text("Space added between letters, in 1/1000 em (negative: tighter)").changed();
    ui.add_space(4.0);
    ui.weak("Set the extrusion depth above 0 to make the text a solid, then add a bevel to its edges. Bold, italic, line height and letter spacing apply to the whole text; put <b>…</b> or <i>…</i> round letters to style only those. Position, rotation and scale are in Hierarchy & Scene; materials are made in 3D Materials & Textures.");
    if edited {
        apply(&ctx, Action::EditText(row.id, props));
    }
}

/// The Export panel's rows: the label and the existing File › Export command each one runs.
const EXPORTS: [(&str, &str); 3] = [
    ("Quick Export as PNG", "file.export.quickExportAsPng"),
    ("Export As…", "file.export.exportAs"),
    ("Render Video…", "file.export.renderVideo"),
];

/// Export: one button per existing export command. An error goes to the status line, as for a menu command.
pub(super) fn export(app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    for (label, command) in EXPORTS {
        let width = ui.available_width();
        if ui.add_sized([width, 24.0], egui::Button::new(label)).clicked()
            && let Err(message) = crate::menus::invoke(app, &ctx, command, serde_json::json!({}))
        {
            app.ui.status = message;
            app.ui.status_error = true;
        }
    }
}
