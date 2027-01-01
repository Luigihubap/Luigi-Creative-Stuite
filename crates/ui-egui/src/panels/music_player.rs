//! Luigi Music Player: local audio files and playlists. Playback runs on its own thread, so it goes
//! on when the workspace changes, the tab is hidden or the window is minimized.

use std::path::PathBuf;

use crate::LabsGraphicsApp;

#[cfg(target_arch = "wasm32")]
pub(crate) fn panel(_app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
    ui.label("The music player is in the desktop app.");
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn version() -> u64 {
    0
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use desktop::{panel, version};

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::sync::{Mutex, MutexGuard, OnceLock};
    use std::time::Duration;

    use super::{LabsGraphicsApp, PathBuf};

    const AUDIO: &[&str] = &["mp3", "wav", "flac", "ogg", "m4a", "aac"];

    enum Cmd {
        Add(Vec<PathBuf>),
        Load(PathBuf),
        Save(PathBuf),
        Play(usize),
        Toggle,
        Next,
        Previous,
        Volume(f32),
        Remove(usize),
        Clear,
    }

    #[derive(Clone)]
    struct State {
        tracks: Vec<PathBuf>,
        current: usize,
        playing: bool,
        volume: f32,
        error: String,
    }

    static STATE: Mutex<State> = Mutex::new(State { tracks: Vec::new(), current: 0, playing: false, volume: 0.7, error: String::new() });
    static VERSION: AtomicU64 = AtomicU64::new(0);
    static SENDER: OnceLock<Sender<Cmd>> = OnceLock::new();

    fn state() -> MutexGuard<'static, State> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes whenever the panel has something new to show.
    pub(crate) fn version() -> u64 {
        VERSION.load(Ordering::Relaxed)
    }

    fn sender() -> &'static Sender<Cmd> {
        SENDER.get_or_init(|| {
            let (tx, rx) = channel();
            if let Err(e) = std::thread::Builder::new().name("luigi-music".into()).spawn(move || run(rx)) {
                state().error = e.to_string();
            }
            tx
        })
    }

    fn send(cmd: Cmd) {
        let _ = sender().send(cmd);
        VERSION.fetch_add(1, Ordering::Relaxed);
    }

    fn remembered() -> Option<PathBuf> {
        Some(dirs::config_dir()?.join("LuigiCreativeStudio").join("playlist.m3u"))
    }

    fn read_list(path: &std::path::Path) -> Vec<PathBuf> {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let base = path.parent().map(PathBuf::from).unwrap_or_default();
        text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| base.join(l)).filter(|p| p.is_file()).collect()
    }

    fn write_list(path: &std::path::Path, tracks: &[PathBuf]) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, tracks.iter().map(|p| format!("{}\n", p.display())).collect::<String>())
    }

    struct Player {
        stream: Option<rodio::OutputStream>,
        sink: Option<rodio::Sink>,
    }

    impl Player {
        fn start(&mut self, index: usize) -> Result<(), String> {
            self.sink = None;
            let path = state().tracks.get(index).cloned().ok_or("no track")?;
            if self.stream.is_none() {
                self.stream = Some(rodio::OutputStreamBuilder::open_default_stream().map_err(|e| format!("No sound device: {e}"))?);
            }
            let stream = self.stream.as_ref().ok_or("No sound device")?;
            let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
            let source = rodio::Decoder::try_from(file).map_err(|e| format!("Can't play this file: {e}"))?;
            let sink = rodio::Sink::connect_new(stream.mixer());
            sink.set_volume(state().volume);
            sink.append(source);
            self.sink = Some(sink);
            Ok(())
        }

        fn play(&mut self, index: usize) {
            let result = self.start(index);
            let mut s = state();
            s.current = index;
            s.playing = result.is_ok();
            s.error = result.err().unwrap_or_default();
        }
    }

    fn run(rx: Receiver<Cmd>) {
        if let Some(path) = remembered() {
            state().tracks = read_list(&path);
            VERSION.fetch_add(1, Ordering::Relaxed);
        }
        let mut player = Player { stream: None, sink: None };
        loop {
            let cmd = match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(cmd) => Some(cmd),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let (count, current, playing) = {
                let s = state();
                (s.tracks.len(), s.current, s.playing)
            };
            let mut list_changed = false;
            match cmd {
                // The track ended: go on to the next one.
                None => {
                    if playing && player.sink.as_ref().is_some_and(rodio::Sink::empty) {
                        if count > 0 {
                            player.play((current + 1) % count);
                        }
                    } else {
                        continue;
                    }
                }
                Some(Cmd::Add(files)) => {
                    state().tracks.extend(files);
                    list_changed = true;
                }
                Some(Cmd::Load(path)) => {
                    player.sink = None;
                    let mut s = state();
                    s.tracks = read_list(&path);
                    s.current = 0;
                    s.playing = false;
                    list_changed = true;
                }
                Some(Cmd::Save(path)) => {
                    let tracks = state().tracks.clone();
                    if let Err(e) = write_list(&path, &tracks) {
                        state().error = e.to_string();
                    }
                }
                Some(Cmd::Play(i)) => player.play(i),
                Some(Cmd::Toggle) => match &player.sink {
                    Some(sink) if playing => {
                        sink.pause();
                        state().playing = false;
                    }
                    Some(sink) => {
                        sink.play();
                        state().playing = true;
                    }
                    None if count > 0 => player.play(current.min(count - 1)),
                    None => {}
                },
                Some(Cmd::Next) if count > 0 => player.play((current + 1) % count),
                Some(Cmd::Previous) if count > 0 => player.play((current + count - 1) % count),
                Some(Cmd::Next | Cmd::Previous) => {}
                Some(Cmd::Volume(v)) => {
                    state().volume = v;
                    if let Some(sink) = &player.sink {
                        sink.set_volume(v);
                    }
                }
                Some(Cmd::Remove(i)) if i < count => {
                    if i == current {
                        player.sink = None;
                    }
                    let mut s = state();
                    s.tracks.remove(i);
                    if i == current {
                        s.playing = false;
                    } else if i < current {
                        s.current -= 1;
                    }
                    list_changed = true;
                }
                Some(Cmd::Remove(_)) => {}
                Some(Cmd::Clear) => {
                    player.sink = None;
                    let mut s = state();
                    s.tracks.clear();
                    s.current = 0;
                    s.playing = false;
                    list_changed = true;
                }
            }
            if list_changed && let Some(path) = remembered() {
                let tracks = state().tracks.clone();
                if let Err(e) = write_list(&path, &tracks) {
                    state().error = e.to_string();
                }
            }
            VERSION.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Shows a file dialog off the UI thread and sends what was chosen to the player.
    fn pick(ctx: &egui::Context, dialog: impl FnOnce() -> Option<Cmd> + Send + 'static) {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Some(cmd) = dialog() {
                send(cmd);
                ctx.request_repaint();
            }
        });
    }

    pub(crate) fn panel(_app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
        let _ = sender();
        let s = state().clone();
        let name = |p: &PathBuf| p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        ui.label(egui::RichText::new(s.tracks.get(s.current).map_or_else(|| "No music yet".to_owned(), name)).strong());
        ui.horizontal(|ui| {
            if ui.button("⏮").on_hover_text("Previous").clicked() {
                send(Cmd::Previous);
            }
            if ui.button(if s.playing { "⏸" } else { "▶" }).on_hover_text("Play / Pause").clicked() {
                send(Cmd::Toggle);
            }
            if ui.button("⏭").on_hover_text("Next").clicked() {
                send(Cmd::Next);
            }
            let mut volume = s.volume * 100.0;
            if ui.add(egui::Slider::new(&mut volume, 0.0..=100.0).show_value(false).text("Volume")).changed() {
                send(Cmd::Volume(volume / 100.0));
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Add music…").clicked() {
                pick(ui.ctx(), || rfd::FileDialog::new().add_filter("Audio", AUDIO).pick_files().map(Cmd::Add));
            }
            if ui.button("Open playlist…").clicked() {
                pick(ui.ctx(), || rfd::FileDialog::new().add_filter("Playlist", &["m3u", "m3u8"]).pick_file().map(Cmd::Load));
            }
            if ui.button("Save playlist…").clicked() {
                pick(ui.ctx(), || rfd::FileDialog::new().add_filter("Playlist", &["m3u"]).set_file_name("Luigi playlist.m3u").save_file().map(Cmd::Save));
            }
            if ui.button("Clear").clicked() {
                send(Cmd::Clear);
            }
        });
        if !s.error.is_empty() {
            ui.colored_label(egui::Color32::LIGHT_RED, &s.error);
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, track) in s.tracks.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.small_button("✖").on_hover_text("Remove").clicked() {
                        send(Cmd::Remove(i));
                    }
                    if ui.selectable_label(i == s.current, name(track)).clicked() {
                        send(Cmd::Play(i));
                    }
                });
            }
        });
    }
}
