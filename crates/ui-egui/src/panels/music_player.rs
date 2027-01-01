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

#[cfg(target_arch = "wasm32")]
pub(crate) fn take_drops(_ctx: &egui::Context) {}

#[cfg(target_arch = "wasm32")]
pub(crate) fn show(_app: &mut LabsGraphicsApp, _ctx: &egui::Context, _area: egui::Rect) {}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use desktop::{panel, show, take_drops, version};

#[cfg(not(target_arch = "wasm32"))]
mod desktop {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
        /// Jump to a point of the track, from 0 to 1.
        Seek(f32),
        Shuffle,
        Repeat,
    }

    #[derive(Clone)]
    struct State {
        tracks: Vec<PathBuf>,
        current: usize,
        playing: bool,
        volume: f32,
        error: String,
        position: Duration,
        length: Duration,
        shuffle: bool,
        repeat: bool,
    }

    static STATE: Mutex<State> = Mutex::new(State {
        tracks: Vec::new(),
        current: 0,
        playing: false,
        volume: 0.7,
        error: String::new(),
        position: Duration::ZERO,
        length: Duration::ZERO,
        shuffle: false,
        repeat: false,
    });
    static VERSION: AtomicU64 = AtomicU64::new(0);
    static SENDER: OnceLock<Sender<Cmd>> = OnceLock::new();

    fn state() -> MutexGuard<'static, State> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes whenever the panel has something new to show.
    pub(crate) fn version() -> u64 {
        VERSION.load(Ordering::Relaxed).wrapping_mul(2) + u64::from(OPEN.load(Ordering::Relaxed))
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
            state().length = rodio::Source::total_duration(&source).unwrap_or_default();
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
            s.position = Duration::ZERO;
            s.playing = result.is_ok();
            s.error = result.err().unwrap_or_default();
        }
    }

    /// The track after `current`: the next in the list, or another one at random with shuffle on.
    fn following(current: usize, count: usize) -> usize {
        if count > 1 && state().shuffle {
            let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize);
            (current + 1 + seed / 1000 % (count - 1)) % count
        } else {
            (current + 1) % count.max(1)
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
                            let next = if state().repeat { current.min(count - 1) } else { following(current, count) };
                            player.play(next);
                        }
                    } else {
                        if let Some(sink) = &player.sink {
                            state().position = sink.get_pos();
                        }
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
                Some(Cmd::Next) if count > 0 => player.play(following(current, count)),
                Some(Cmd::Previous) if count > 0 => player.play((current + count - 1) % count),
                Some(Cmd::Next | Cmd::Previous) => {}
                Some(Cmd::Seek(to)) => {
                    let length = state().length;
                    if let Some(sink) = &player.sink {
                        match sink.try_seek(length.mul_f32(to.clamp(0.0, 1.0))) {
                            Ok(()) => state().position = sink.get_pos(),
                            Err(e) => state().error = format!("Can't jump in this file: {e}"),
                        }
                    }
                }
                Some(Cmd::Shuffle) => {
                    let mut s = state();
                    s.shuffle = !s.shuffle;
                }
                Some(Cmd::Repeat) => {
                    let mut s = state();
                    s.repeat = !s.repeat;
                }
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

    static OPEN: AtomicBool = AtomicBool::new(false);
    static SMALL: AtomicBool = AtomicBool::new(false);
    static PLAYLIST: AtomicBool = AtomicBool::new(false);

    const BLUE: egui::Color32 = egui::Color32::from_rgb(38, 132, 255);
    const WIDTH: f32 = 244.0;

    fn name(path: &std::path::Path) -> String {
        path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn clock(time: Duration) -> String {
        format!("{:02}:{:02}", time.as_secs() / 60, time.as_secs() % 60)
    }

    fn open_player() {
        OPEN.store(true, Ordering::Relaxed);
        SMALL.store(false, Ordering::Relaxed);
    }

    /// The player inside its tab; "Float" turns it into a window that can be moved.
    pub(crate) fn panel(_app: &mut LabsGraphicsApp, ui: &mut egui::Ui) {
        let _ = sender();
        let floating = OPEN.load(Ordering::Relaxed);
        if ui.small_button(if floating { "Dock here" } else { "Float" }).clicked() {
            if floating {
                OPEN.store(false, Ordering::Relaxed);
            } else {
                open_player();
            }
            ui.ctx().request_repaint();
        }
        if !floating {
            let s = state().clone();
            egui::ScrollArea::vertical().show(ui, |ui| player(ui, &s, false, true));
        }
    }

    #[derive(Clone, Copy)]
    enum Icon {
        Play,
        Pause,
        Previous,
        Next,
        Shuffle,
        Repeat,
        List,
        Minimize,
        Restore,
        Close,
        Note,
    }

    /// A button with a drawn icon: the app's fonts have no media symbols.
    fn icon(ui: &mut egui::Ui, kind: Icon, side: f32, on: bool, tip: &str) -> bool {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
        let response = response.on_hover_text(tip);
        let painter = ui.painter();
        let c = rect.center();
        let r = side * 0.24;
        let main = matches!(kind, Icon::Play | Icon::Pause) && side > 30.0;
        if main {
            painter.circle_filled(c, side / 2.0, BLUE);
        } else if response.hovered() {
            painter.rect_filled(rect, 5.0, egui::Color32::from_white_alpha(18));
        }
        let color = if main {
            egui::Color32::WHITE
        } else if on {
            BLUE
        } else {
            ui.visuals().text_color()
        };
        let line = egui::Stroke::new(1.6, color);
        let at = |x: f32, y: f32| c + egui::vec2(x * r, y * r);
        let tri = |points: [(f32, f32); 3]| {
            painter.add(egui::Shape::convex_polygon(points.iter().map(|p| at(p.0, p.1)).collect(), color, egui::Stroke::NONE));
        };
        let seg = |a: (f32, f32), b: (f32, f32)| {
            painter.line_segment([at(a.0, a.1), at(b.0, b.1)], line);
        };
        match kind {
            Icon::Play => tri([(-0.6, -1.0), (1.0, 0.0), (-0.6, 1.0)]),
            Icon::Pause => {
                seg((-0.45, -0.9), (-0.45, 0.9));
                seg((0.45, -0.9), (0.45, 0.9));
            }
            Icon::Previous => {
                tri([(0.9, -0.9), (-0.6, 0.0), (0.9, 0.9)]);
                seg((-0.9, -0.9), (-0.9, 0.9));
            }
            Icon::Next => {
                tri([(-0.9, -0.9), (0.6, 0.0), (-0.9, 0.9)]);
                seg((0.9, -0.9), (0.9, 0.9));
            }
            Icon::Shuffle => {
                seg((-1.0, -0.7), (1.0, 0.7));
                seg((-1.0, 0.7), (1.0, -0.7));
                tri([(1.4, -0.9), (0.6, -0.9), (1.0, -0.2)]);
                tri([(1.4, 0.9), (0.6, 0.9), (1.0, 0.2)]);
            }
            Icon::Repeat => {
                seg((-1.0, 0.1), (-1.0, -0.6));
                seg((-1.0, -0.6), (0.8, -0.6));
                seg((1.0, -0.1), (1.0, 0.6));
                seg((1.0, 0.6), (-0.8, 0.6));
                tri([(0.7, -1.1), (1.3, -0.6), (0.7, -0.1)]);
                tri([(-0.7, 0.1), (-1.3, 0.6), (-0.7, 1.1)]);
            }
            Icon::List => {
                for y in [-0.7, 0.0, 0.7] {
                    seg((-0.9, y), (0.9, y));
                }
            }
            Icon::Minimize => seg((-0.8, 0.0), (0.8, 0.0)),
            Icon::Restore => {
                seg((-0.8, 0.4), (0.0, -0.4));
                seg((0.0, -0.4), (0.8, 0.4));
            }
            Icon::Close => {
                seg((-0.7, -0.7), (0.7, 0.7));
                seg((-0.7, 0.7), (0.7, -0.7));
            }
            Icon::Note => {
                seg((-0.2, 0.7), (-0.2, -0.8));
                seg((-0.2, -0.8), (0.9, -1.0));
                seg((0.9, -1.0), (0.9, 0.5));
                painter.circle_filled(at(-0.55, 0.7), r * 0.4, color);
                painter.circle_filled(at(0.55, 0.5), r * 0.4, color);
            }
        }
        response.clicked()
    }

    /// A thin rounded bar; returns the point clicked or dragged to, from 0 to 1.
    fn bar(ui: &mut egui::Ui, width: f32, value: f32) -> Option<f32> {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 12.0), egui::Sense::click_and_drag());
        let track = egui::Rect::from_center_size(rect.center(), egui::vec2(width, 4.0));
        let mut filled = track;
        filled.set_width(width * value.clamp(0.0, 1.0));
        ui.painter().rect_filled(track, 2.0, egui::Color32::from_gray(85));
        ui.painter().rect_filled(filled, 2.0, BLUE);
        (response.clicked() || response.drag_stopped()).then(|| response.interact_pointer_pos().map(|p| (p.x - rect.left()) / width)).flatten()
    }

    fn player(ui: &mut egui::Ui, s: &State, small: bool, docked: bool) {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        let title = s.tracks.get(s.current).map_or_else(|| "No music yet".to_owned(), |p| name(p));
        let play = if s.playing { Icon::Pause } else { Icon::Play };
        ui.horizontal(|ui| {
            icon(ui, Icon::Note, 20.0, true, "Drag the player to move it");
            ui.add_sized([WIDTH - 104.0, 20.0], egui::Label::new(if small { title.as_str() } else { "Luigi Music Player" }).truncate().selectable(false));
            if small {
                if icon(ui, play, 20.0, false, "Play / Pause") {
                    send(Cmd::Toggle);
                }
            }
            let (kind, tip) = if small { (Icon::Restore, "Show the whole player") } else { (Icon::Minimize, "Minimize") };
            if !docked && icon(ui, kind, 20.0, false, tip) {
                SMALL.store(!small, Ordering::Relaxed);
            }
            if !docked && icon(ui, Icon::Close, 20.0, false, "Close (music keeps playing)") {
                OPEN.store(false, Ordering::Relaxed);
            }
        });
        if small {
            return;
        }
        ui.horizontal(|ui| {
            let (cover, _) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
            ui.painter().rect_filled(cover, 6.0, egui::Color32::from_gray(55));
            ui.scope_builder(egui::UiBuilder::new().max_rect(cover.shrink(4.0)), |ui| {
                icon(ui, Icon::Note, 36.0, true, "");
            });
            ui.vertical(|ui| {
                ui.set_width(WIDTH - 52.0);
                ui.add(egui::Label::new(egui::RichText::new(&title).strong()).truncate());
                let of =
                    if s.tracks.is_empty() { "Open the playlist to add music".to_owned() } else { format!("Track {} of {}", s.current + 1, s.tracks.len()) };
                ui.add(egui::Label::new(egui::RichText::new(of).small().weak()).truncate());
            });
        });
        let done = if s.length.is_zero() { 0.0 } else { s.position.as_secs_f32() / s.length.as_secs_f32() };
        if let Some(to) = bar(ui, WIDTH, done) {
            send(Cmd::Seek(to));
        }
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(clock(s.position)).small());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(egui::RichText::new(clock(s.length)).small()));
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = (WIDTH - 4.0 * 28.0 - 36.0) / 4.0;
            if icon(ui, Icon::Shuffle, 28.0, s.shuffle, "Shuffle") {
                send(Cmd::Shuffle);
            }
            if icon(ui, Icon::Previous, 28.0, false, "Previous") {
                send(Cmd::Previous);
            }
            if icon(ui, play, 36.0, false, "Play / Pause") {
                send(Cmd::Toggle);
            }
            if icon(ui, Icon::Next, 28.0, false, "Next") {
                send(Cmd::Next);
            }
            if icon(ui, Icon::Repeat, 28.0, s.repeat, "Repeat this track") {
                send(Cmd::Repeat);
            }
        });
        ui.vertical_centered(|ui| {
            if icon(ui, Icon::List, 26.0, PLAYLIST.load(Ordering::Relaxed), "Playlist") {
                PLAYLIST.fetch_xor(true, Ordering::Relaxed);
            }
        });
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Volume").small().weak());
            if let Some(volume) = bar(ui, WIDTH - 56.0, s.volume) {
                send(Cmd::Volume(volume.clamp(0.0, 1.0)));
            }
        });
        if !s.error.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(&s.error).color(egui::Color32::LIGHT_RED)).wrap());
        }
    }

    fn playlist(ui: &mut egui::Ui, s: &State) {
        let drop = egui::Button::new("Drag and drop music here,\nor click to select music");
        if ui.add_sized([ui.available_width(), 72.0], drop).clicked() {
            pick(ui.ctx(), || rfd::FileDialog::new().add_filter("Audio", AUDIO).pick_files().map(Cmd::Add));
        }
        ui.horizontal(|ui| {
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
        ui.separator();
        egui::ScrollArea::vertical().max_height(260.0).min_scrolled_height(260.0).auto_shrink([false, false]).show(ui, |ui| {
            if s.tracks.is_empty() {
                ui.weak("No music yet.");
            }
            for (i, track) in s.tracks.iter().enumerate() {
                ui.horizontal(|ui| {
                    if icon(ui, Icon::Close, 18.0, false, "Remove") {
                        send(Cmd::Remove(i));
                    }
                    ui.spacing_mut().button_padding.y = 2.0;
                    if ui.add(egui::Button::selectable(i == s.current, name(track)).truncate()).clicked() {
                        send(Cmd::Play(i));
                    }
                });
            }
        });
        ui.separator();
        ui.vertical_centered(|ui| {
            if ui.add_sized([90.0, 26.0], egui::Button::new("OK")).clicked() {
                PLAYLIST.store(false, Ordering::Relaxed);
                // OK starts the music; a track already playing carries on.
                if !s.playing && !s.tracks.is_empty() {
                    send(Cmd::Play(s.current.min(s.tracks.len() - 1)));
                }
            }
        });
    }

    /// While the playlist is open, dropped music goes into it and not to the canvas.
    pub(crate) fn take_drops(ctx: &egui::Context) {
        if !PLAYLIST.load(Ordering::Relaxed) {
            return;
        }
        let dropped = ctx.input_mut(|i| std::mem::take(&mut i.raw.dropped_files));
        let music: Vec<PathBuf> = dropped
            .iter()
            .map(|file| file.path().to_path_buf())
            .filter(|path| path.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO.iter().any(|a| e.eq_ignore_ascii_case(a))))
            .collect();
        if !music.is_empty() {
            send(Cmd::Add(music));
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    /// The floating player and its playlist, kept inside `area`.
    pub(crate) fn show(_app: &mut LabsGraphicsApp, ctx: &egui::Context, area: egui::Rect) {
        let s = state().clone();
        if OPEN.load(Ordering::Relaxed) {
            let _ = sender();
            let small = SMALL.load(Ordering::Relaxed);
            egui::Window::new("Luigi Music Player")
                .id(egui::Id::new("luigi-music-player"))
                .title_bar(false)
                .resizable(false)
                .default_pos(egui::pos2(area.right() - 300.0, area.bottom() - 300.0))
                .constrain_to(area)
                .show(ctx, |ui| player(ui, &s, small, false));
        }
        if PLAYLIST.load(Ordering::Relaxed) {
            let mut open = true;
            egui::Window::new("Playlist")
                .id(egui::Id::new("luigi-music-playlist"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .pivot(egui::Align2::CENTER_CENTER)
                .default_pos(area.center())
                .constrain_to(area)
                .show(ctx, |ui| playlist(ui, &s));
            if !open {
                PLAYLIST.store(false, Ordering::Relaxed);
            }
        }
        if s.playing {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}
