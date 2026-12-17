#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![deny(unsafe_op_in_unsafe_fn)]
// Shared verbatim with the protected native Windows app. The ones that call
// Windows directly have Linux and macOS counterparts in src/portable/, with the
// same names and the parts of the interface this reader uses.
#[cfg(windows)]
#[allow(dead_code)]
#[allow(clippy::collapsible_if)] // Shared production code retains Rust 1.85 syntax.
#[path = "../../../windows/QuranMushaf.Native/src/audio.rs"]
mod audio;
#[cfg(not(windows))]
#[path = "portable/audio.rs"]
mod audio;
mod audio_bridge;
#[cfg(windows)]
#[allow(dead_code)]
#[allow(clippy::collapsible_if)] // Shared production code retains Rust 1.85 syntax.
#[path = "../../../windows/QuranMushaf.Native/src/audio_cache.rs"]
mod audio_cache;
#[cfg(windows)]
mod audio_qa;
mod audio_types;
mod controls;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/file_integrity.rs"]
mod file_integrity;
mod first_run_probe;
#[cfg(windows)]
mod gpu_choice;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/http_security.rs"]
mod http_security;
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/listening_layout.rs"]
mod listening_layout;
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/mp3.rs"]
mod mp3;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/owned_file.rs"]
mod owned_file;
#[cfg(not(windows))]
#[path = "portable/owned_file.rs"]
mod owned_file;
mod page_animation;
mod player_qa;
mod preferences;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/profile_file.rs"]
mod profile_file;
#[cfg(not(windows))]
#[path = "portable/profile_file.rs"]
mod profile_file;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/range_stream.rs"]
mod range_stream;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/scoped_store.rs"]
mod scoped_store;
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/timed_audio.rs"]
mod timed_audio;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/timed_store.rs"]
mod timed_store;
// These source files are shared verbatim. Slint receives pixels and source hit
// coordinates; it never shapes, normalizes or substitutes the Quran text.
#[allow(dead_code)]
// Keep the shared production source's Rust 1.85-compatible spelling intact.
#[allow(clippy::manual_is_multiple_of)]
#[path = "../../../windows/QuranMushaf.Native/src/app_core.rs"]
mod app_core;
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/data.rs"]
mod data;
mod fast_connect;
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/outlines.rs"]
mod outlines;
mod page_cache;
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/page_turn.rs"]
mod page_turn;
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/quran_shape.rs"]
mod quran_shape;
mod reader;
// Recite (beta): listening to the reader's own recitation. Not on Intel Macs,
// where the ONNX Runtime has no build (see build.rs).
#[cfg(recite)]
mod recite;
#[cfg(recite)]
mod recite_model;
#[cfg_attr(not(recite), allow(dead_code))]
mod recite_view;
// The recitation engine on every platform (see recitation/mod.rs).
#[cfg_attr(feature = "native-audio", allow(dead_code, unused_imports))]
mod recitation;
#[cfg(windows)]
#[allow(dead_code)]
#[allow(clippy::collapsible_if)]
#[path = "../../../windows/QuranMushaf.Native/src/render.rs"]
mod render;
#[cfg(not(windows))]
#[path = "portable/render.rs"]
mod render;
mod shortcuts;
mod surah_search;
mod swipe;
mod theme;
mod turn_queue;
// The portable page renderer: HarfRust shaping, Skrifa outlines, tiny-skia.
mod portable_outlines;
mod portable_render;
mod portable_text;
// Complete tafsir books downloaded from Quran.com into the profile.
#[cfg(windows)]
#[allow(dead_code)]
#[path = "../../../windows/QuranMushaf.Native/src/tafsir_library.rs"]
mod tafsir_library;
// Linux and macOS: the same library, generated from the native file by
// tools/port_tafsir_library.py with portable HTTPS and file calls.
#[cfg(not(windows))]
#[allow(dead_code)]
#[path = "portable/tafsir_library.rs"]
mod tafsir_library;
// On Windows, tests compare the Linux and macOS copy of the reciter list with
// the native one, and run the tafsir library's tests on the portable copy.
#[cfg(all(test, windows))]
#[path = "portable/audio.rs"]
mod portable_audio_list;
#[cfg(all(test, windows))]
#[allow(dead_code)]
#[path = "portable/tafsir_library.rs"]
mod portable_tafsir_library;

use reader::{Engine, Rendered, SearchResult};
use serde_json::{Value, json};
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, Model, ModelRc, SharedPixelBuffer, VecModel};
use std::{
    cell::{Cell, RefCell},
    fs::{self, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Condvar, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
slint::include_modules!();
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Clone, Copy, PartialEq)]
struct View {
    page: u32,
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
    arabic: bool,
    selection: Option<(u32, u32)>,
    style: reader::RenderStyle,
    clock_minute: u64,
}
#[derive(Clone)]
struct RenderRequest {
    navigation: bool,
    from_page: i32,
    generation: i32,
    view: View,
}
enum Task {
    Render(RenderRequest),
    Search(i32, String, bool, i32),
    Pick(i32, f32, f32, PickKind),
    Hover(i32, i32, f32, f32),
    Resolve(i32, (u32, u32), i32, bool, ResolveKind),
    Prefetch(i32, View),
    Warm(u32, bool),
    Sections,
}
#[derive(Clone, Copy)]
enum PickKind {
    Study,
    Menu {
        x: f32,
        y: f32,
    },
    /// A recited word, for what was heard there; tafsir otherwise, if
    /// `study` says a left click opens it.
    Word {
        x: f32,
        y: f32,
        study: bool,
    },
}
#[derive(Clone, Copy)]
enum ResolveKind {
    Study,
    Recitation,
}
struct Verse {
    key: (u32, u32),
    page: u32,
    word: Option<recite_view::PageWord>,
}
type PendingResolve = (i32, (u32, u32), i32, bool, ResolveKind);
#[derive(Default)]
struct Pending {
    render: Option<RenderRequest>,
    search: Option<(i32, String, bool, i32)>,
    pick: Option<(i32, f32, f32, PickKind)>,
    hover: Option<(i32, i32, f32, f32)>,
    resolve: Option<PendingResolve>,
    sections: bool,
    stop: bool,
    prefetch: std::collections::VecDeque<(i32, View)>,
    warm: Option<(u32, bool)>,
}
#[derive(Default)]
struct Queue {
    pending: Mutex<Pending>,
    wake: Condvar,
}
impl Queue {
    fn push(&self, task: Task) {
        if let Ok(mut pending) = self.pending.lock() {
            match task {
                Task::Render(value) => pending.render = Some(value),
                Task::Search(id, value, arabic, mode) => {
                    pending.search = Some((id, value, arabic, mode))
                }
                Task::Pick(id, x, y, kind) => pending.pick = Some((id, x, y, kind)),
                Task::Hover(id, sequence, x, y) => pending.hover = Some((id, sequence, x, y)),
                Task::Resolve(id, key, step, arabic, kind) => {
                    pending.resolve = Some((id, key, step, arabic, kind))
                }
                Task::Sections => pending.sections = true,
                Task::Warm(page, contextual) => pending.warm = Some((page, contextual)),
                Task::Prefetch(id, view) => {
                    if pending.prefetch.len() < 2 {
                        pending.prefetch.push_back((id, view));
                    }
                }
            }
            self.wake.notify_one();
        }
    }
    fn next(&self) -> Option<Task> {
        let mut p = self.pending.lock().ok()?;
        loop {
            if p.stop {
                return None;
            }
            if let Some((id, x, y, kind)) = p.pick.take() {
                return Some(Task::Pick(id, x, y, kind));
            }
            if let Some((id, key, step, arabic, kind)) = p.resolve.take() {
                return Some(Task::Resolve(id, key, step, arabic, kind));
            }
            if let Some((id, q, arabic, mode)) = p.search.take() {
                return Some(Task::Search(id, q, arabic, mode));
            }
            if let Some(r) = p.render.take() {
                // Drawing the page does everything warming would.
                p.warm = None;
                return Some(Task::Render(r));
            }
            if let Some((page, contextual)) = p.warm.take() {
                return Some(Task::Warm(page, contextual));
            }
            if let Some((id, sequence, x, y)) = p.hover.take() {
                return Some(Task::Hover(id, sequence, x, y));
            }
            if let Some((id, view)) = p.prefetch.pop_front() {
                return Some(Task::Prefetch(id, view));
            }
            // Section lists and page ends are only needed later: never before
            // the first page is drawn.
            if std::mem::take(&mut p.sections) {
                return Some(Task::Sections);
            }
            p = self.wake.wait(p).ok()?;
        }
    }
    fn stop(&self) {
        if let Ok(mut p) = self.pending.lock() {
            p.stop = true;
            self.wake.notify_one();
        }
    }
    fn drop_neighbors(&self) {
        if let Ok(mut p) = self.pending.lock() {
            p.prefetch.clear();
        }
    }
    /// Prepares the spreads on both sides, the one in the reading direction
    /// first: after a turn forward the next turn is most likely forward too,
    /// and the spread just left is the one to come back to.
    fn prepare_neighbors(&self, generation: i32, view: View, single: bool, backward: bool) {
        if let Ok(mut p) = self.pending.lock() {
            p.prefetch.clear();
            if view.selection.is_some() {
                return;
            }
            let order = if backward { [-1, 1] } else { [1, -1] };
            for direction in order {
                let page = app_core::destination(view.page, direction, single);
                if page != view.page {
                    p.prefetch.push_back((
                        generation,
                        View {
                            page,
                            selection: None,
                            ..view
                        },
                    ));
                }
            }
            self.wake.notify_one();
        }
    }
}
struct RenderOutput {
    generation: i32,
    page: u32,
    raster: Rendered,
    probe: Option<(f32, f32, (u32, u32))>,
    study: Option<(String, String)>,
    navigation: bool,
    prefetched: bool,
}
/// Juz, hizb and rub starts, and the last verse of each page.
type SectionData = ([Vec<(u32, u32)>; 3], Vec<(u32, u32)>);
enum Output {
    Render(i32, std::result::Result<RenderOutput, String>),
    Search(i32, std::result::Result<Vec<SearchResult>, String>),
    Pick(i32, PickKind, std::result::Result<Option<Verse>, String>),
    Hover(i32, i32, Arc<reader::HoverResult>),
    Resolve(i32, ResolveKind, std::result::Result<Verse, String>),
    Fatal(String),
    Prefetched(i32, Vec<u32>, usize),
    Sections(std::result::Result<SectionData, String>),
}
struct Worker {
    queue: Arc<Queue>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.queue.stop();
        // Delivery observes this stop signal even if an early UI error leaves
        // the receiver alive. COM is always released on the worker's thread.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn start_worker(
    root: PathBuf,
    ui: slint::Weak<ReaderWindow>,
    library: Option<Arc<tafsir_library::Library>>,
) -> (Worker, mpsc::Receiver<Output>) {
    let queue = Arc::new(Queue::default());
    let work = queue.clone();
    // One waiting output and one coalesced render request bound retained pixels.
    let (tx, rx) = mpsc::sync_channel(1);
    let thread = thread::spawn(move || {
        let send = |mut output| {
            loop {
                match tx.try_send(output) {
                    Ok(()) => {
                        return ui
                            .upgrade_in_event_loop(|ui| ui.invoke_worker_ready())
                            .is_ok();
                    }
                    Err(mpsc::TrySendError::Disconnected(_)) => return false,
                    Err(mpsc::TrySendError::Full(waiting)) => {
                        output = waiting;
                        let Ok(pending) = work.pending.lock() else {
                            return false;
                        };
                        if pending.stop {
                            return false;
                        }
                        // One retained result remains bounded. Sleeping on the
                        // queue condition avoids polling CPU and lets stop()
                        // interrupt delivery on every success/error close path.
                        let Ok((pending, _)) =
                            work.wake.wait_timeout(pending, Duration::from_millis(25))
                        else {
                            return false;
                        };
                        if pending.stop {
                            return false;
                        }
                    }
                }
            }
        };
        let mut engine = match Engine::open(root) {
            Ok(engine) => engine,
            Err(error) => {
                send(Output::Fatal(error.to_string()));
                return;
            }
        };
        // Downloaded tafsir books are read here, from the same library the
        // Download manager updates.
        if let Some(library) = library {
            engine.set_study_library(library);
        }
        let mut native_generation = 0;
        let mut prepared = page_cache::Cache::<View, reader::Prepared>::default();
        while let Some(task) = work.next() {
            let output = match task {
                Task::Render(request) => {
                    let v = request.view;
                    let cached = prepared.take(&v);
                    let prefetched = cached.is_some();
                    let result = match cached {
                        Some(page) => Ok(engine.activate(page)),
                        None => engine.render_styled(
                            v.page,
                            v.width,
                            v.height,
                            v.scale,
                            v.arabic,
                            v.selection,
                            v.style,
                        ),
                    }
                    .and_then(|raster| {
                        native_generation = request.generation;
                        let probe = engine.probe_hit();
                        let study = v
                            .selection
                            .map(|key| {
                                engine
                                    .study_source(key, v.style.study_source)
                                    .map(|text| (engine.reference_label(key, v.arabic), text))
                            })
                            .transpose()?;
                        Ok(RenderOutput {
                            generation: request.generation,
                            page: v.page,
                            raster,
                            probe,
                            study,
                            navigation: request.navigation,
                            prefetched,
                        })
                    })
                    .map_err(|error| error.to_string());
                    // While reciting, every word changes the page's key, so a
                    // neighbour drawn now would be thrown away at the next word.
                    let listening = v.style.recite != 0
                        && recite_view::current().is_some_and(|r| r.current.is_some());
                    if listening {
                        work.drop_neighbors();
                    } else if let Ok(output) = &result {
                        let r = &output.raster;
                        work.prepare_neighbors(
                            request.generation,
                            v,
                            r.single_page,
                            request.navigation && (v.page as i32) < request.from_page,
                        );
                    }
                    Output::Render(request.generation, result)
                }
                Task::Sections => Output::Sections(
                    engine
                        .section_starts()
                        .and_then(|sections| Ok((sections, engine.page_last_verses()?)))
                        .map_err(|e| e.to_string()),
                ),
                Task::Search(id, query, arabic, mode) => Output::Search(
                    id,
                    engine
                        .search_mode(&query, arabic, mode)
                        .map_err(|e| e.to_string()),
                ),
                Task::Warm(page, contextual) => {
                    let began = Instant::now();
                    let result = engine.warm(page, contextual);
                    if portable_render::timing_enabled() {
                        eprintln!(
                            "[timing] page {page} warmed in {:.1} ms: {result:?}",
                            began.elapsed().as_secs_f64() * 1000.
                        );
                    }
                    continue;
                }
                Task::Prefetch(id, view) => {
                    if id != native_generation {
                        continue;
                    }
                    if !prepared.contains(&view) {
                        let original_hit = engine.probe_hit();
                        if let Ok(page) = engine.prepare_styled(
                            view.page,
                            view.width,
                            view.height,
                            view.scale,
                            view.arabic,
                            view.selection,
                            view.style,
                        ) {
                            let bytes = page.raster.rgba.len();
                            if portable_render::timing_enabled() {
                                eprintln!(
                                    "[timing] page {} prepared in advance in {:.1} ms",
                                    view.page, page.raster.elapsed_ms
                                );
                            }
                            prepared.insert(view, page, bytes);
                        }
                        if engine.probe_hit() != original_hit {
                            send(Output::Fatal(
                                "Preparing an adjacent page changed the active hit map".into(),
                            ));
                            return;
                        }
                    }
                    Output::Prefetched(
                        id,
                        prepared
                            .keys()
                            .filter_map(|key| {
                                let mut comparable = *key;
                                comparable.page = view.page;
                                (comparable == view).then_some(key.page)
                            })
                            .collect(),
                        prepared.bytes(),
                    )
                }
                Task::Pick(id, x, y, kind) => {
                    let key = (id == native_generation)
                        .then(|| engine.hit(x, y))
                        .flatten();
                    let word = match kind {
                        PickKind::Word { .. } if key.is_some() => engine.hit_word(x, y),
                        _ => None,
                    };
                    let result = key
                        .map(|key| engine.page_for(key).map(|page| Verse { key, page, word }))
                        .transpose()
                        .map_err(|e| e.to_string());
                    Output::Pick(id, kind, result)
                }
                Task::Hover(id, sequence, x, y) => {
                    let rectangles = if id == native_generation {
                        engine.hover_result(x, y)
                    } else {
                        Arc::new(reader::HoverResult::default())
                    };
                    Output::Hover(id, sequence, rectangles)
                }
                Task::Resolve(id, key, step, arabic, kind) => {
                    let _ = arabic;
                    let result = engine
                        .step_ayah(key, step)
                        .and_then(|key| {
                            engine.page_for(key).map(|page| Verse {
                                key,
                                page,
                                word: None,
                            })
                        })
                        .map_err(|e| e.to_string());
                    Output::Resolve(id, kind, result)
                }
            };
            if !send(output) {
                break;
            }
        }
    });
    (
        Worker {
            queue,
            thread: Some(thread),
        },
        rx,
    )
}

#[derive(Default)]
struct State {
    prefetched_pages: Vec<u32>,
    prefetch_bytes: usize,
    prime_scheduled: Option<i32>,
    settle_scheduled: Option<i32>,
    #[cfg(target_os = "macos")]
    pace_first_turn: bool,
    drag_finish: Option<(bool, u32)>,
    book_turns: u64,
    primed_turns: u64,
    page: u32,
    selection: Option<(u32, u32)>,
    selection_page: u32,
    generation: i32,
    search_id: i32,
    search_completed_id: Option<i32>,
    requested: Option<View>,
    committed: i32,
    hover_sequence: i32,
    render_count: u64,
    hits: Vec<SearchResult>,
    probe: Option<(f32, f32, (u32, u32))>,
    last: Value,
    qa_pixels: Option<(Vec<u8>, u32, u32)>,
    qa: bool,
    motion_progress: f32,
    turn_last_redraw: Option<Instant>,
    turns: turn_queue::TurnQueue,
    turn_redraw_intervals: Vec<f64>,
    turn_progress_samples: Vec<f32>,
    turn_monitor_millihertz: Option<u32>,
    reference_generation: i32,
    context: Option<((u32, u32), u32)>,
    saved_bookmarks: Vec<preferences::Bookmark>,
    recitation: Option<(u32, u32)>,
    opening: Option<u32>,
    surahs: Vec<data::Surah>,
    section_pages: [Vec<(u32, u32)>; 3],
    /// An ayah opened from search: highlighted for a while, without tafsir.
    quiet_selection: Option<(u32, u32)>,
    /// The last verse on each page, once the worker has read it.
    pub page_last: Vec<(u32, u32)>,
    /// The current shortcut for each of shortcuts::ACTIONS.
    pub shortcuts: [String; 7],
    /// Changes whenever the recitation view does; 0 when none is shown.
    recite_generation: u64,
}
fn hover_view_matches(ui: &ReaderWindow, state: &State) -> bool {
    state.generation == state.committed
        && state.requested.is_some_and(|view| {
            view.width == ui.get_canvas_w()
                && view.height == ui.get_canvas_h()
                && view.scale == ui.window().scale_factor()
        })
}
fn request_render(ui: &ReaderWindow, state: &Rc<RefCell<State>>, queue: &Queue) {
    request_render_with_intent(ui, state, queue, false);
}
fn request_render_with_intent(
    ui: &ReaderWindow,
    state: &Rc<RefCell<State>>,
    queue: &Queue,
    navigation: bool,
) {
    let width = ui.get_canvas_w();
    let height = ui.get_canvas_h();
    if width < 200. || height < 160. {
        return;
    }
    let mut state = state.borrow_mut();
    let view = View {
        page: state.page.max(1),
        width,
        height,
        scale: ui.window().scale_factor(),
        dark: ui.get_dark(),
        arabic: ui.get_arabic(),
        selection: state.selection,
        style: reader::RenderStyle {
            theme: ui.get_theme().clamp(0, 4) as u32,
            contextual: ui.get_contextual(),
            show_clock: ui.get_show_clock(),
            clock_24: ui.get_clock_24(),
            single_page: ui.get_single_page(),
            study_source: ui.get_study_source().clamp(0, 9) as u32,
            recitation: state.recitation,
            opening: state.opening,
            recite: state.recite_generation,
        },
        clock_minute: if ui.get_show_clock() && !state.qa {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() / 60)
        } else {
            0
        },
    };
    if state.requested == Some(view) {
        return;
    }
    // The clock's next minute is the only change: it waits for the pages to
    // settle (it is checked every 30 seconds) rather than stop a turn.
    if state.requested.is_some_and(|shown| {
        View {
            clock_minute: shown.clock_minute,
            ..view
        } == shown
    }) && (!state.turns.is_empty()
        || ui.get_turn_running()
        || ui.get_drag_active()
        || ui.get_render_busy())
    {
        return;
    }
    // Jumps, resizes and setting changes replace whatever was waiting to turn.
    if !navigation {
        state.turns.clear();
    }
    state.motion_progress = 0.;
    state.turn_last_redraw = None;
    state.turn_redraw_intervals.clear();
    state.turn_progress_samples.clear();
    state.prefetched_pages.clear();
    state.prefetch_bytes = 0;
    state.prime_scheduled = None;
    state.settle_scheduled = None;
    state.generation = state.generation.wrapping_add(1).max(1);
    state.hover_sequence = state.hover_sequence.wrapping_add(1);
    state.requested = Some(view);
    let generation = state.generation;
    let first_page = state.render_count == 0;
    drop(state);
    if first_page {
        startup_mark(&format!(
            "page requested at {}x{} scale {}",
            view.width, view.height, view.scale
        ));
    }
    ui.set_hover_rects(ModelRc::new(VecModel::from(Vec::<HoverRect>::new())));
    ui.set_turn_running(false);
    #[cfg(target_os = "macos")]
    ui.set_paced_turn_progress(-1.);
    ui.set_turn_priming(false);
    ui.set_previous_book(slint::Image::default());
    ui.set_next_book(slint::Image::default());
    ui.set_page_fading(false);
    ui.set_render_generation(generation);
    ui.set_render_busy(true);
    ui.set_render_status(
        if view.arabic {
            "جارٍ فتح الصفحة…"
        } else {
            "Opening page…"
        }
        .into(),
    );
    queue.push(Task::Render(RenderRequest {
        navigation,
        from_page: ui.get_rendered_page(),
        generation,
        view,
    }));
}
fn set_page(
    ui: &ReaderWindow,
    state: &Rc<RefCell<State>>,
    queue: &Queue,
    page: u32,
    selection: Option<(u32, u32)>,
) {
    set_page_with_intent(ui, state, queue, page, selection, false);
}
fn set_page_with_intent(
    ui: &ReaderWindow,
    state: &Rc<RefCell<State>>,
    queue: &Queue,
    page: u32,
    selection: Option<(u32, u32)>,
    navigation: bool,
) {
    let visible_page = {
        let s = state.borrow();
        let single = s.last["singlePage"]
            .as_bool()
            .unwrap_or(ui.get_single_page());
        if !single && app_core::spread(s.page) == app_core::spread(page) {
            s.page
        } else {
            page
        }
    };
    {
        let mut s = state.borrow_mut();
        s.page = visible_page;
        if s.selection != selection {
            s.selection_page = if selection.is_some() { page } else { 0 };
        }
        s.selection = selection;
        s.context = None;
        s.reference_generation = s.reference_generation.wrapping_add(1).max(1);
    }
    ui.set_page(visible_page as i32);
    ui.set_page_input(visible_page.to_string().into());
    if selection.is_none() {
        ui.set_study_body("".into());
        if ui.get_panel() == "study" {
            ui.set_panel("".into());
        }
    }
    request_render_with_intent(ui, state, queue, navigation);
    ui.invoke_preferences_changed();
}
fn page_number(value: &str) -> Option<u32> {
    if value.chars().count() > 12 {
        return None;
    }
    let ascii: String = value
        .trim()
        .chars()
        .map(|c| match c {
            '\u{0660}'..='\u{0669}' => char::from_u32('0' as u32 + c as u32 - 0x0660).unwrap(),
            '\u{06f0}'..='\u{06f9}' => char::from_u32('0' as u32 + c as u32 - 0x06f0).unwrap(),
            _ => c,
        })
        .collect();
    ascii.parse::<u32>().ok().filter(|n| (1..=604).contains(n))
}
#[cfg(not(windows))]
fn motion_preference() -> bool {
    true
}
#[cfg(windows)]
fn motion_preference() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut i32, flags: u32) -> i32;
    }
    let mut enabled = 0;
    unsafe { SystemParametersInfoW(0x1042, 0, &mut enabled, 0) == 0 || enabled != 0 }
}

fn resource_root() -> Result<PathBuf> {
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(index) = args.iter().position(|a| a == "--resources") {
        return Ok(
            PathBuf::from(args.get(index + 1).ok_or("Missing resources path")?).canonicalize()?,
        );
    }
    let beside = std::env::current_exe()?
        .parent()
        .ok_or("Executable parent missing")?
        .to_path_buf();
    // Next to the app everywhere; then where an installed Linux app keeps its
    // data (bin/../share/quran-mushaf-reader) or a macOS app bundle its
    // resources (Contents/MacOS/../Resources/Mushaf).
    let places = [
        beside.join("Resources"),
        #[cfg(all(unix, not(target_os = "macos")))]
        beside.join("../share/quran-mushaf-reader/Resources"),
        #[cfg(target_os = "macos")]
        beside.join("../Resources/Mushaf"),
    ];
    if let Some(local) = places.iter().find(|place| place.is_dir()) {
        return Ok(local.canonicalize()?);
    }
    // Developer fallback reads only the already verified native package. Release
    // builds leave it out, so the executable carries no build-machine path.
    #[cfg(debug_assertions)]
    {
        Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../outputs/native-preview-v0.2.29/Resources")
            .canonicalize()?)
    }
    #[cfg(not(debug_assertions))]
    {
        Err("The Resources folder was not found beside the application. Keep it next to the app, or pass --resources <folder>.".into())
    }
}
fn png(path: &Path, bytes: &[u8], width: u32, height: u32) -> Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(bytes)?;
    writer.finish()?;
    Ok(())
}
fn json_file(path: &Path, value: &Value) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.write_all(b"\n")?;
    Ok(())
}

fn next_queued_turn(ui: &ReaderWindow, state: &Rc<RefCell<State>>) {
    if ui.get_render_busy() || ui.get_drag_active() {
        return;
    }
    let next = state.borrow_mut().turns.pop();
    if let Some(turn) = next {
        if ui.get_panel().is_empty() && !ui.get_context_open() {
            if turn.swiped {
                turn_queue::set_next_ms(turn_queue::WAITING_SWIPE_MS);
            }
            ui.invoke_navigate(turn.steps);
        } else {
            state.borrow_mut().turns.clear();
        }
    }
}

/// Search results added to the panel at a time (and by each Show more).
const RESULT_PAGE: usize = 80;

fn search_entry(hit: &SearchResult) -> SearchEntry {
    SearchEntry {
        badge: hit.badge.clone().into(),
        title: hit.title.clone().into(),
        secondary: hit.secondary.clone().into(),
        detail: hit.text.clone().into(),
    }
}

/// How many redraws the window system has delivered, for `QR_TIMING`.
static REDRAW_EVENTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// `QR_SWIPE_TEST=1` swipes by itself and logs how far the page has turned, for
/// checking page turns on a computer whose trackpad is out of reach. Each
/// swipe is (pause before it in ms, reports, pixels per report, ms between).
fn swipe_test(ui: &ReaderWindow) {
    const SWIPES: [(u64, u32, f64, u64); 16] = [
        (3000, 14, 45., 8),
        (350, 14, 45., 8),
        (350, 14, 45., 8),
        (5000, 14, -45., 8),
        (350, 14, -45., 8),
        (5000, 40, 8., 12),
        (5000, 6, 60., 8),
        (3000, 8, 70., 8),
        (110, 8, 70., 8),
        (110, 8, 70., 8),
        (110, 8, 70., 8),
        (110, 8, 70., 8),
        (110, 8, 70., 8),
        (110, 8, 70., 8),
        (110, 8, 70., 8),
        (2500, 14, 45., 8),
    ];
    use winit::event::TouchPhase;
    let mut script = Vec::new();
    let mut at = 0;
    for (number, (pause, reports, pixels, gap)) in SWIPES.into_iter().enumerate() {
        at += pause;
        script.push((at, number, 0., TouchPhase::Started));
        for _ in 0..reports {
            at += gap;
            script.push((at, number, pixels, TouchPhase::Moved));
        }
        at += gap;
        script.push((at, number, 0., TouchPhase::Ended));
    }
    let began = Instant::now();
    let mut swipe = swipe::Swipe::default();
    let mut next = 0;
    let mut last = String::new();
    let weak = ui.as_weak();
    let timer = Rc::new(slint::Timer::default());
    let kept = timer.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(4),
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let now = began.elapsed().as_millis() as u64;
            while let Some(&(at, number, x, phase)) = script.get(next) {
                if at > now {
                    break;
                }
                if phase != TouchPhase::Moved {
                    eprintln!("[swipe] {now} swipe {number} {phase:?}");
                }
                qa_swipe(&ui, &mut swipe, x, phase);
                next += 1;
            }
            let shown = format!(
                "page {} running {} priming {} drag {} progress {:.2}",
                ui.get_page(),
                ui.get_turn_running(),
                ui.get_turn_priming(),
                ui.get_drag_active(),
                ui.get_turn_progress()
            );
            if shown != last {
                eprintln!("[swipe] {now} {shown}");
                last = shown;
            }
            if next == script.len() && now > script[next - 1].0 + 2000 {
                kept.stop();
                let _ = slint::quit_event_loop();
            }
        },
    );
}

/// Lets a turn move once its first frame, held at zero, has been painted.
fn release_primed_turn(
    ui: &ReaderWindow,
    state: &Rc<RefCell<State>>,
    queue: &Arc<Queue>,
    generation: i32,
) {
    if state.borrow().generation != generation || !ui.get_turn_running() || !ui.get_turn_priming() {
        return;
    }
    state.borrow_mut().primed_turns += 1;
    ui.set_turn_priming(false);
    settle_turn(ui, state, queue);
}

/// One trackpad report, `x` logical pixels sideways, for the interface test.
fn qa_swipe(ui: &ReaderWindow, swipe: &mut swipe::Swipe, x: f64, phase: winit::event::TouchPhase) {
    let delta =
        winit::event::MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(x, 0.));
    swipe_scrolled(ui, swipe, delta, phase, 1.);
}

/// Shows the full-screen layout whenever the window really is full screen.
#[cfg(target_os = "macos")]
fn follow_native_fullscreen(ui: &ReaderWindow) {
    if let Some(native) = ui
        .window()
        .with_winit_window(|window| window.fullscreen().is_some())
        && native != ui.get_fullscreen()
    {
        ui.set_fullscreen(native);
    }
}

/// Sideways scrolling over the open Mushaf turns its pages (see swipe.rs).
/// Takes a control's hint away on any press, key or scrolling, and as soon as
/// the pointer is off that control. This does not rely on the control itself,
/// which may be gone by then: the button that starts a download is replaced by
/// its progress, for example.
fn dismiss_hint(ui: &ReaderWindow, event: &winit::event::WindowEvent, scale: f64) {
    use winit::event::WindowEvent;
    let hints = ui.global::<Hints>();
    if hints.get_text().is_empty() {
        return;
    }
    let away = match event {
        WindowEvent::CursorMoved { position, .. } => {
            let (x, y) = ((position.x / scale) as f32, (position.y / scale) as f32);
            x < hints.get_x() - 1.
                || y < hints.get_y() - 1.
                || x > hints.get_x() + hints.get_w() + 1.
                || y > hints.get_y() + hints.get_h() + 1.
        }
        WindowEvent::MouseInput { .. }
        | WindowEvent::KeyboardInput { .. }
        | WindowEvent::MouseWheel { .. }
        | WindowEvent::CursorLeft { .. }
        | WindowEvent::Resized(_)
        | WindowEvent::Focused(false) => true,
        _ => false,
    };
    if away {
        hints.invoke_clear();
    }
}

fn swipe_scrolled(
    ui: &ReaderWindow,
    swipe: &mut swipe::Swipe,
    delta: winit::event::MouseScrollDelta,
    phase: winit::event::TouchPhase,
    scale: f64,
) {
    use winit::event::{MouseScrollDelta, TouchPhase};
    static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);
    let now = START.elapsed().as_secs_f64() * 1000.;
    let action = if !ui.invoke_swipe_allowed() {
        // A panel or menu is open: it scrolls, and the page stays.
        swipe.cancel()
    } else {
        match delta {
            MouseScrollDelta::LineDelta(x, y) => swipe.lines(x.into(), y.into(), now),
            MouseScrollDelta::PixelDelta(delta) => swipe.pixels(
                delta.x / scale,
                delta.y / scale,
                match phase {
                    TouchPhase::Started => swipe::Phase::Started,
                    TouchPhase::Moved => swipe::Phase::Moved,
                    TouchPhase::Ended => swipe::Phase::Ended,
                    TouchPhase::Cancelled => swipe::Phase::Cancelled,
                },
                now,
            ),
        }
    };
    if portable_render::timing_enabled()
        && (phase != TouchPhase::Moved || action != swipe::Action::None)
        && !matches!(action, swipe::Action::Progress(_))
    {
        eprintln!(
            "[fingers] {now:.0} {phase:?} {delta:?} {action:?} racing {}",
            swipe.racing()
        );
    }
    apply_swipe(ui, swipe, action);
}

fn apply_swipe(ui: &ReaderWindow, swipe: &mut swipe::Swipe, action: swipe::Action) {
    use swipe::Action;
    match action {
        Action::None => {}
        Action::Begin(direction) => {
            // With motion off there is no fold to hold; letting go turns.
            // Racing through the book, pages change without turning.
            if ui.get_motion_enabled() && !ui.get_drag_active() && !swipe.racing() {
                turn_queue::set_racing(false);
                ui.set_turn_top(false);
                ui.invoke_begin_page_drag(direction);
                if ui.get_drag_active() {
                    ui.invoke_follow_swipe();
                    return;
                }
            }
            swipe.refuse();
        }
        Action::Progress(progress) => {
            if ui.get_drag_active() {
                // The page follows at a speed the eye can keep up with.
                ui.set_swipe_target(progress);
            }
        }
        Action::End(finish) => {
            ui.set_drag_release_speed(swipe.release_speed() as f32);
            ui.invoke_end_page_drag(finish);
            ui.set_drag_release_speed(-1.);
        }
        Action::Step(direction) => {
            turn_queue::set_racing(swipe.racing());
            ui.set_drag_release_speed(swipe.release_speed() as f32);
            ui.invoke_navigate(direction);
            ui.set_drag_release_speed(-1.);
        }
    }
}

/// Records a running turn's progress every 16 ms, for QA only. On macOS the
/// display link draws frames without the window-event hook seeing them, so this
/// measures the animation's clock, not frames presented.
#[cfg(target_os = "macos")]
fn sample_turn_progress(ui: &ReaderWindow, state: &Rc<RefCell<State>>, generation: i32) {
    {
        let mut s = state.borrow_mut();
        if !s.qa || s.generation != generation || !ui.get_turn_running() {
            return;
        }
        let now = Instant::now();
        s.motion_progress = ui.get_turn_progress();
        if s.turn_progress_samples.len() < 240 {
            let progress = s.motion_progress;
            s.turn_progress_samples.push(progress);
        }
        if let Some(previous) = s.turn_last_redraw.replace(now)
            && s.turn_redraw_intervals.len() < 240
        {
            s.turn_redraw_intervals
                .push(now.duration_since(previous).as_secs_f64() * 1000.);
        }
    }
    let weak = ui.as_weak();
    let state = state.clone();
    slint::Timer::single_shot(Duration::from_millis(16), move || {
        if let Some(ui) = weak.upgrade() {
            sample_turn_progress(&ui, &state, generation);
        }
    });
}

// Advance at most one 60 Hz step per timer callback. A Metal compilation
// can block the main thread, including this timer and the display link.
// Dropping that time gives the next draw the next fold position.
#[cfg(target_os = "macos")]
fn advance_paced_turn(
    ui: &ReaderWindow,
    state: &Rc<RefCell<State>>,
    generation: i32,
    duration_ms: u64,
    elapsed_ms: u64,
    finish: impl FnOnce(&ReaderWindow) + 'static,
) {
    let weak = ui.as_weak();
    let state = state.clone();
    if elapsed_ms == duration_ms {
        slint::Timer::single_shot(Duration::from_millis(10), move || {
            if let Some(ui) = weak.upgrade() {
                finish(&ui);
            }
        });
        return;
    }
    let step = 16.min(duration_ms - elapsed_ms);
    slint::Timer::single_shot(Duration::from_millis(step), move || {
        if let Some(ui) = weak.upgrade()
            && state.borrow().generation == generation
            && ui.get_turn_running()
        {
            let elapsed_ms = elapsed_ms + step;
            let t = elapsed_ms as f32 / duration_ms as f32;
            // Quadratic ease-out, as the declarative turn curve.
            ui.set_paced_turn_progress(1. - (1. - t).powi(2));
            advance_paced_turn(&ui, &state, generation, duration_ms, elapsed_ms, finish);
        }
    });
}

fn settle_turn(ui: &ReaderWindow, state: &Rc<RefCell<State>>, queue: &Arc<Queue>) {
    if ui.get_turn_priming() || ui.get_drag_active() || !ui.get_turn_running() {
        return;
    }
    let mut s = state.borrow_mut();
    let generation = s.generation;
    if s.settle_scheduled == Some(generation) {
        return;
    }
    s.settle_scheduled = Some(generation);
    #[cfg(target_os = "macos")]
    let pace = s.pace_first_turn && s.drag_finish.is_none();
    let (commit, original) = s.drag_finish.take().unwrap_or((true, 0));
    drop(s);
    let duration_ms = if commit {
        ui.get_turn_duration().max(0) as u64
    } else {
        180
    };
    #[cfg(target_os = "macos")]
    {
        if pace {
            ui.set_paced_turn_progress(0.);
        }
        sample_turn_progress(ui, state, generation);
    }
    let finish_state = state.clone();
    let queue = queue.clone();
    let finish = move |ui: &ReaderWindow| {
        finish_turn(ui, &finish_state, &queue, generation, commit, original);
    };
    #[cfg(target_os = "macos")]
    if pace {
        advance_paced_turn(ui, state, generation, duration_ms, 0, finish);
        return;
    }
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(duration_ms + 10), move || {
        if let Some(ui) = weak.upgrade() {
            finish(&ui);
        }
    });
}

/// Ends the running turn: on its new page, or back on `original`.
fn finish_turn(
    ui: &ReaderWindow,
    state: &Rc<RefCell<State>>,
    queue: &Arc<Queue>,
    generation: i32,
    commit: bool,
    original: u32,
) {
    if state.borrow().generation != generation || !ui.get_turn_running() {
        return;
    }
    ui.set_book_image(if commit {
        ui.get_next_book()
    } else {
        ui.get_previous_book()
    });
    ui.set_rendered_page(if commit {
        ui.get_turn_target_page()
    } else {
        original as i32
    });
    ui.set_turn_running(false);
    #[cfg(target_os = "macos")]
    if ui.get_paced_turn_progress() >= 0. {
        state.borrow_mut().pace_first_turn = false;
        ui.set_paced_turn_progress(-1.);
    }
    ui.set_turn_priming(false);
    ui.set_drag_canceling(false);
    ui.set_previous_book(slint::Image::default());
    ui.set_next_book(slint::Image::default());
    ui.set_render_busy(false);
    if commit {
        next_queued_turn(ui, state);
    } else {
        set_page(ui, state, queue, original, None);
    }
}

/// Make the page raster transparent outside its rounded paper frame, so the
/// sheets drawn behind the book show through without clipping every frame.
/// Pixels inside the frame keep their exact native values; only the canvas
/// margin and the anti-aliased rounded edge receive alpha.
fn clear_outside_frame(
    buffer: &mut SharedPixelBuffer<slint::Rgba8Pixel>,
    source_w: f32,
    source_h: f32,
    frame: [f32; 4],
) {
    let (width, height) = (buffer.width() as usize, buffer.height() as usize);
    if width == 0
        || height == 0
        || source_w <= 0.
        || source_h <= 0.
        || frame[2] <= 0.
        || frame[3] <= 0.
    {
        return;
    }
    let (sx, sy) = (width as f32 / source_w, height as f32 / source_h);
    // Frame edges and corner radius in pixels.
    let (left, top) = (frame[0] * sx, frame[1] * sy);
    let (right, bottom) = (left + frame[2] * sx, top + frame[3] * sy);
    let radius = 12. * sx.min(sy);
    let pixels = buffer.make_mut_slice();
    for row in 0..height {
        let y = row as f32 + 0.5;
        let line = &mut pixels[row * width..(row + 1) * width];
        let vertical = (y - top + 0.5)
            .clamp(0., 1.)
            .min((bottom - y + 0.5).clamp(0., 1.));
        if vertical <= 0. {
            line.iter_mut()
                .for_each(|p| *p = slint::Rgba8Pixel::new(0, 0, 0, 0));
            continue;
        }
        // Horizontal inset of the rounded corner on this row.
        let corner = if y < top + radius {
            top + radius - y
        } else if y > bottom - radius {
            y - (bottom - radius)
        } else {
            0.
        };
        let inset = if corner > 0. {
            radius
                - (radius * radius - corner.min(radius).powi(2))
                    .max(0.)
                    .sqrt()
        } else {
            0.
        };
        let (from, to) = (left + inset, right - inset);
        // Inside the frame coverage is 1 and nothing changes: on rows clear of
        // the top and bottom edges only the columns at the two sides are
        // visited, instead of every pixel of the page on the UI thread.
        let (sides, rest) = if vertical < 1. {
            (0..width, width..width)
        } else {
            let left_end = ((from.max(0.).ceil() as usize) + 1).min(width);
            let right_start = ((to - 1.).floor().max(0.) as usize)
                .max(left_end)
                .min(width);
            (0..left_end, right_start..width)
        };
        for col in sides.chain(rest) {
            let p = &mut line[col];
            let x = col as f32 + 0.5;
            let horizontal = (x - from + 0.5)
                .clamp(0., 1.)
                .min((to - x + 0.5).clamp(0., 1.));
            let coverage = horizontal * vertical;
            if coverage < 1. {
                p.a = (p.a as f32 * coverage).round() as u8;
                if p.a == 0 {
                    *p = slint::Rgba8Pixel::new(0, 0, 0, 0);
                }
            }
        }
    }
}

fn apply_output(ui: &ReaderWindow, state: &Rc<RefCell<State>>, queue: &Arc<Queue>, output: Output) {
    match output {
        Output::Sections(result) => match result {
            Ok((sections, page_last)) => {
                state.borrow_mut().page_last = page_last;
                show_current_surah(ui, state);
                let choices = |arabic: bool| {
                    let rows = |list: &Vec<(u32, u32)>, en: &str, ar: &str| {
                        let rows: Vec<slint::SharedString> = list
                            .iter()
                            .map(|(n, page)| {
                                if arabic {
                                    format!("{ar} {n} · الصفحة {page}")
                                } else {
                                    format!("{en} {n} · Page {page}")
                                }
                                .into()
                            })
                            .collect();
                        ModelRc::new(VecModel::from(rows))
                    };
                    SectionChoices {
                        juz: rows(&sections[0], "Juz", "الجزء"),
                        hizb: rows(&sections[1], "Hizb", "الحزب"),
                        rub: rows(&sections[2], "Rub", "الربع"),
                    }
                };
                ui.set_sections_en(choices(false));
                ui.set_sections_ar(choices(true));
                state.borrow_mut().section_pages = sections;
            }
            Err(error) => ui.set_render_status(error.into()),
        },
        Output::Prefetched(id, pages, bytes) => {
            let mut s = state.borrow_mut();
            if id == s.generation {
                s.prefetched_pages = pages;
                s.prefetch_bytes = bytes;
            }
        }
        Output::Render(id, Ok(output)) => {
            let mut s = state.borrow_mut();
            if id != s.generation {
                return;
            }
            let r = output.raster;
            let old_book = ui.get_book_image();
            let old_page = ui.get_rendered_page();
            let can_turn = output.navigation
                && output.study.is_none()
                && ui.get_panel().is_empty()
                && !ui.get_study_closing()
                && ui.get_motion_enabled()
                && old_page != output.page as i32
                && old_book.size().width == r.pixel_width
                && old_book.size().height == r.pixel_height
                && ui.get_image_x() == r.source.x
                && ui.get_image_y() == r.source.y
                && ui.get_image_w() == r.source.w
                && ui.get_image_h() == r.source.h
                && s.last["singlePage"].as_bool() == Some(r.single_page)
                && s.requested
                    .is_some_and(|view| ui.get_presented_theme() == view.style.theme as i32)
                && page_animation::turn_raster_fits(r.rgba.len());
            // Racing through the book: the new pages just fade in.
            let racing = can_turn && turn_queue::racing();
            let native_turn = can_turn && !racing;
            let mut buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                &r.rgba,
                r.pixel_width,
                r.pixel_height,
            );
            clear_outside_frame(
                &mut buffer,
                r.source.w,
                r.source.h,
                [
                    r.book_bounds.x - r.source.x,
                    r.book_bounds.y - r.source.y,
                    r.book_bounds.w,
                    r.book_bounds.h,
                ],
            );
            let presented_theme = s.requested.map_or(ui.get_theme(), |v| v.style.theme as i32);
            if native_turn {
                s.book_turns += 1;
                s.turn_monitor_millihertz = ui
                    .window()
                    .with_winit_window(|window| {
                        window
                            .current_monitor()
                            .and_then(|monitor| monitor.refresh_rate_millihertz())
                    })
                    .flatten();
            }
            s.committed = output.generation;
            s.render_count += 1;
            if portable_render::timing_enabled() {
                eprintln!(
                    "[timing] page {} shown {:.0} ms after launch; prepared in {:.1} ms{}{}",
                    output.page,
                    LAUNCHED
                        .get()
                        .map_or(0., |t| t.elapsed().as_secs_f64() * 1000.),
                    r.elapsed_ms,
                    if output.prefetched {
                        ", ready in advance"
                    } else {
                        ""
                    },
                    if native_turn { ", turning" } else { "" },
                );
            }
            s.probe = output.probe;
            s.last = json!({"generation":output.generation,"page":output.page,"nativePreparationMs":r.elapsed_ms,"pixelWidth":r.pixel_width,"pixelHeight":r.pixel_height,"transferBytes":r.rgba.len(),"source":[r.source.x,r.source.y,r.source.w,r.source.h],"bookBounds":[r.book_bounds.x,r.book_bounds.y,r.book_bounds.w,r.book_bounds.h],"singlePage":r.single_page,"interactiveLines":r.interactive_lines,"pixelFingerprintNotAuthenticityHash":if s.qa { format!("{:016x}", reader::fingerprint(&r.rgba)) } else { String::new() },"probe":output.probe});
            s.last["prefetched"] = json!(output.prefetched);
            if s.qa {
                // What Slint is given: the raster with the margin outside the rounded
                // frame made transparent. Only its opaque pixels must match exactly.
                s.qa_pixels = Some((buffer.as_bytes().to_vec(), r.pixel_width, r.pixel_height));
            }
            // UI property change callbacks may open a panel and clear hover,
            // both of which access State. Never hold its borrow across them.
            drop(s);
            // A new theme on the same page fades in over the old one, on the
            // GPU, with the interface colours following (start-theme-fade).
            let theme_fade = !native_turn
                && ui.get_motion_enabled()
                && presented_theme != ui.get_presented_theme()
                && old_page == output.page as i32
                && old_book.size().width == r.pixel_width
                && old_book.size().height == r.pixel_height
                && ui.get_image_w() == r.source.w
                && ui.get_image_h() == r.source.h;
            ui.set_previous_book(if native_turn || theme_fade || racing {
                old_book
            } else {
                slint::Image::default()
            });
            ui.set_page_fading(false);
            ui.set_presented_theme(presented_theme);
            ui.set_theme_phase(1.);
            if theme_fade {
                ui.invoke_start_theme_fade();
            } else {
                ui.set_theme_fading(false);
            }
            let next_book = slint::Image::from_rgba8(buffer);
            if native_turn {
                ui.set_turn_priming(true);
                ui.set_next_book(next_book);
                ui.set_turn_target_page(output.page as i32);
                // Elsewhere the turn starts from the winit redraw that paints
                // its first frame. On macOS 14 and later Slint draws from a
                // display link that never passes through that event (see
                // i-slint-backend-winit frame_throttle/apple_display_link.rs),
                // so two frames on a clock stand in for it. Everywhere, a turn
                // whose redraw never comes starts anyway: waiting left it, and
                // every key after it, stuck.
                let generation = state.borrow().generation;
                let weak = ui.as_weak();
                let state = state.clone();
                let queue = queue.clone();
                let start_after = if cfg!(target_os = "macos") { 34 } else { 250 };
                slint::Timer::single_shot(Duration::from_millis(start_after), move || {
                    let Some(ui) = weak.upgrade() else {
                        return;
                    };
                    let mut s = state.borrow_mut();
                    if s.generation != generation || s.prime_scheduled == Some(generation) {
                        return;
                    }
                    s.prime_scheduled = Some(generation);
                    let turn_ms = turn_queue::next_turn_ms(!s.turns.is_empty());
                    let keep_release_ms = s.drag_finish.is_some();
                    drop(s);
                    if !cfg!(target_os = "macos") && portable_render::timing_enabled() {
                        eprintln!(
                            "[timing] page turn started without waiting for a redraw; {} redraws so far, visible {:?}",
                            REDRAW_EVENTS.load(std::sync::atomic::Ordering::Relaxed),
                            ui.window()
                                .with_winit_window(|window| window.is_visible())
                                .flatten()
                        );
                    }
                    if !keep_release_ms {
                        ui.set_turn_duration(turn_ms);
                    }
                    release_primed_turn(&ui, &state, &queue, generation);
                });
            } else {
                ui.set_book_image(next_book);
                ui.set_next_book(slint::Image::default());
                if racing {
                    ui.invoke_start_page_fade();
                }
            }
            ui.set_image_x(r.source.x);
            ui.set_image_y(r.source.y);
            ui.set_image_w(r.source.w);
            ui.set_image_h(r.source.h);
            ui.invoke_raster_applied();
            ui.set_book_x(r.book_bounds.x - r.source.x);
            ui.set_book_y(r.book_bounds.y - r.source.y);
            ui.set_book_w(r.book_bounds.w);
            ui.set_book_h(r.book_bounds.h);
            ui.set_book_single(r.single_page);
            if !native_turn {
                ui.set_rendered_page(output.page as i32);
            }
            ui.set_render_busy(native_turn);
            if native_turn {
                ui.set_turn_single(r.single_page);
                ui.set_turn_direction(if output.page as i32 > old_page { 1 } else { -1 });
                // Animated bindings are lazy. Their initial zero must be
                // evaluated before the consuming turn subtree is created;
                // otherwise its first read can start from an old dirty tick
                // and immediately resolve to the final value.
                let _ = ui.get_turn_progress();
                ui.set_turn_running(true);
            }
            ui.set_render_status(
                if ui.get_arabic() {
                    "اختر آية لقراءة تفسيرها"
                } else {
                    "Select a verse to read its translation"
                }
                .into(),
            );
            show_current_surah(ui, state);
            // A page drew: an earlier drawing failure no longer applies.
            if ui.get_error_retry() {
                ui.set_error_text("".into());
                ui.set_error_retry(false);
            }
            let (right, left) = data::spread(output.page);
            ui.set_label(
                if r.single_page && ui.get_arabic() {
                    format!("الصفحة {} من 604", output.page)
                } else if r.single_page {
                    format!("Page {} of 604", output.page)
                } else if ui.get_arabic() {
                    format!("الصفحات {}–{} من 604", right, left.unwrap_or(right))
                } else {
                    format!("Pages {}–{} of 604", right, left.unwrap_or(right))
                }
                .into(),
            );
            if let Some((title, body)) = output.study {
                let quiet = {
                    let s = state.borrow();
                    s.quiet_selection.is_some() && s.quiet_selection == s.selection
                };
                if !quiet || ui.get_panel() == "study" {
                    ui.set_study_title(title.into());
                    ui.set_study_body(body.into());
                }
            }
            if !native_turn {
                next_queued_turn(ui, state);
            }
        }
        Output::Render(id, Err(error)) => {
            let mut s = state.borrow_mut();
            if id != s.generation {
                return;
            }
            s.requested = None;
            s.turns.clear();
            drop(s);
            ui.set_render_busy(false);
            ui.set_render_status(format!("Reader prototype: {error}").into());
            show_error(
                ui,
                "This page couldn't be drawn.",
                "تعذّر عرض هذه الصفحة.",
                &error,
                true,
            );
        }
        Output::Fatal(error) => {
            ui.set_render_busy(false);
            show_error(
                ui,
                "Page drawing stopped. Close the app and open it again.",
                "توقّف عرض الصفحات. أغلق التطبيق ثم افتحه مجددًا.",
                &error,
                false,
            );
            ui.set_render_status(format!("Reader prototype: {error}").into());
        }
        Output::Search(id, result) => {
            let mut s = state.borrow_mut();
            if id != s.search_id {
                return;
            }
            s.search_completed_id = Some(id);
            ui.set_search_busy(false);
            match result {
                Ok(hits) => {
                    // Text searches can match thousands of ayahs; show them a page at a
                    // time. Browsing lists (all surahs, pages, sections) show in full.
                    let text_search =
                        ui.get_search_mode() == 0 && !ui.get_search_query().trim().is_empty();
                    let shown = if text_search {
                        hits.len().min(RESULT_PAGE)
                    } else {
                        hits.len()
                    };
                    let rows: Vec<_> = hits[..shown].iter().map(search_entry).collect();
                    ui.set_result_total(hits.len() as i32);
                    s.hits = hits;
                    ui.set_results(ModelRc::new(VecModel::from(rows)));
                    ui.set_search_status(
                        if s.hits.is_empty() {
                            if ui.get_arabic() {
                                "لا توجد نتائج مطابقة."
                            } else {
                                "No matching results."
                            }
                        } else {
                            ""
                        }
                        .into(),
                    );
                }
                Err(error) => {
                    s.hits.clear();
                    ui.set_results(ModelRc::new(VecModel::from(Vec::<SearchEntry>::new())));
                    ui.set_result_total(0);
                    ui.set_search_status(
                        if ui.get_arabic() {
                            "تعذّر البحث. حاول مرة أخرى."
                        } else {
                            "Search failed. Please try again."
                        }
                        .into(),
                    );
                    ui.set_render_status(error.into());
                }
            }
        }
        Output::Pick(id, kind, result) => {
            if id != state.borrow().committed || ui.get_render_busy() {
                return;
            }
            match result {
                Ok(Some(verse)) => match kind {
                    PickKind::Word { x, y, study } => {
                        let shown = match verse.word {
                            Some(recite_view::PageWord::Word { first, last }) => {
                                ui.invoke_recite_word(first as i32, last as i32, x, y)
                            }
                            _ => false,
                        };
                        if !shown && study {
                            ui.set_follow_recitation(false);
                            state.borrow_mut().quiet_selection = None;
                            state.borrow_mut().selection = Some(verse.key);
                            state.borrow_mut().selection_page = verse.page;
                            ui.set_panel("study".into());
                            request_render(ui, state, queue);
                        }
                    }
                    PickKind::Study => {
                        ui.set_follow_recitation(false);
                        state.borrow_mut().quiet_selection = None;
                        state.borrow_mut().selection = Some(verse.key);
                        state.borrow_mut().selection_page = verse.page;
                        ui.set_panel("study".into());
                        request_render(ui, state, queue);
                    }
                    PickKind::Menu { x, y } => {
                        let mut s = state.borrow_mut();
                        s.context = Some((verse.key, verse.page));
                        ui.set_context_title(
                            controls::reference_title(&s.surahs, verse.key, ui.get_arabic()).into(),
                        );
                        ui.set_bookmark_present(
                            s.saved_bookmarks.iter().any(|b| b.key() == verse.key),
                        );
                        ui.set_context_x(x);
                        ui.set_context_y(y);
                        // Opening the menu clears hover through a UI callback;
                        // release the state borrow before that callback runs.
                        drop(s);
                        ui.set_context_open(true);
                    }
                },
                Ok(None) => {}
                Err(error) => {
                    ui.set_render_status(error.clone().into());
                    show_error(
                        ui,
                        "That ayah couldn't be opened.",
                        "تعذّر فتح هذه الآية.",
                        &error,
                        false,
                    );
                }
            }
        }
        Output::Hover(id, sequence, rectangles) => {
            let s = state.borrow();
            if id != s.committed
                || sequence != s.hover_sequence
                || !hover_view_matches(ui, &s)
                || ui.get_render_busy()
                || ui.get_context_open()
            {
                return;
            }
            drop(s);
            let rows = rectangles
                .regions
                .iter()
                .map(|r| HoverRect {
                    x: r.x,
                    y: r.y,
                    w: r.w,
                    h: r.h,
                })
                .collect::<Vec<_>>();
            let existing = ui.get_hover_rects();
            if existing.row_count() == rows.len()
                && rows.iter().enumerate().all(|(index, row)| {
                    existing.row_data(index).is_some_and(|current| {
                        current.x == row.x
                            && current.y == row.y
                            && current.w == row.w
                            && current.h == row.h
                    })
                })
            {
                return;
            }
            ui.set_hover_rects(ModelRc::new(VecModel::from(rows)));
            let patches = rectangles
                .patches
                .iter()
                .map(|p| HoverPatch {
                    x: p.rect.x,
                    y: p.rect.y,
                    w: p.rect.w,
                    h: p.rect.h,
                    image: slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                        &p.pixels, p.width, p.height,
                    )),
                })
                .collect::<Vec<_>>();
            ui.set_hover_patches(ModelRc::new(VecModel::from(patches)));
        }
        Output::Resolve(id, kind, result) => {
            if id != state.borrow().reference_generation {
                return;
            }
            match result {
                Ok(verse) => {
                    let selection = match kind {
                        ResolveKind::Study => Some(verse.key),
                        ResolveKind::Recitation => state.borrow().selection,
                    };
                    if matches!(kind, ResolveKind::Study) {
                        state.borrow_mut().quiet_selection = None;
                        ui.set_panel("study".into());
                    }
                    set_page(ui, state, queue, verse.page, selection);
                }
                Err(error) => {
                    ui.set_render_status(error.clone().into());
                    show_error(
                        ui,
                        "That ayah couldn't be opened.",
                        "تعذّر فتح هذه الآية.",
                        &error,
                        false,
                    );
                }
            }
        }
    }
}

/// A problem the reader should see: a short message in the interface language,
/// the technical detail beneath it, and whether trying again could help.
pub(crate) fn show_error(
    ui: &ReaderWindow,
    english: &str,
    arabic: &str,
    detail: &str,
    retry: bool,
) {
    ui.set_error_text(if ui.get_arabic() { arabic } else { english }.into());
    ui.set_error_detail(detail.chars().take(300).collect::<String>().into());
    ui.set_error_retry(retry);
}

/// The study text as styled text: Quran words quoted in {braces} in the theme's
/// green, everything else as written. Markdown punctuation is escaped, so the
/// text is never read as formatting, and line breaks are kept.
fn study_markdown(body: &str, quran: &str) -> String {
    let mut out = String::with_capacity(body.len() + 64);
    let mut depth = 0usize;
    for (index, line) in body.split('\n').enumerate() {
        if index > 0 {
            out.push_str("  \n");
        }
        // Markdown would drop a blank line, and with it the gap it makes.
        if line.trim().is_empty() {
            out.push('\u{a0}');
            continue;
        }
        // A colour run never spans lines; it is reopened on the next one.
        if depth > 0 {
            out.push_str(&format!("<font color=\"{quran}\">"));
        }
        for c in line.chars() {
            if c == '{' {
                if depth == 0 {
                    out.push_str(&format!("<font color=\"{quran}\">"));
                }
                depth += 1;
            }
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(c);
            if c == '}' && depth > 0 {
                depth -= 1;
                if depth == 0 {
                    out.push_str("</font>");
                }
            }
        }
        if depth > 0 {
            out.push_str("</font>");
        }
    }
    out
}

fn restyle_study(ui: &ReaderWindow) {
    let body = ui.get_study_body();
    // The accent green of each theme (UiColors.accent).
    let quran = ["#9bc9ac", "#2c7150", "#2c7150", "#73c7a4", "#72c7bd"]
        [ui.get_theme().clamp(0, 4) as usize];
    let styled = slint::StyledText::from_markdown(&study_markdown(&body, quran))
        .unwrap_or_else(|_| slint::StyledText::from_plain_text(body.as_str()));
    ui.set_study_styled(styled);
    let arabic = mostly_arabic(&body);
    ui.set_study_spacious(arabic);
    ui.set_study_plain(if arabic {
        spacious_arabic(&body).into()
    } else {
        Default::default()
    });
}

/// Whether most letters of `text` are Arabic script.
fn mostly_arabic(text: &str) -> bool {
    let (mut arabic, mut letters) = (0usize, 0usize);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        letters += 1;
        if matches!(c, '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' | '\u{08A0}'..='\u{08FF}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}')
        {
            arabic += 1;
        }
    }
    letters > 0 && arabic * 2 > letters
}

/// Arabic study text for the plain text view, which can space its lines (the
/// styled view cannot). Quran words quoted in {braces} get the Mushaf's ornate
/// brackets, as colour is not available there, and each space between words
/// is widened by a thin space before it. Letter spacing is not used: it would
/// pull the joined Arabic letters apart.
fn spacious_arabic(body: &str) -> String {
    let mut out = String::with_capacity(body.len() * 11 / 10);
    for c in body.chars() {
        match c {
            '{' => out.push('\u{FD3F}'),
            '}' => out.push('\u{FD3E}'),
            // Thin space first, so a line breaks only after the whole gap.
            ' ' => out.push_str("\u{2009} "),
            c => out.push(c),
        }
    }
    out
}

/// The surah being read, marked in the search list: the surah of the last
/// verse on the page shown first.
fn show_current_surah(ui: &ReaderWindow, state: &Rc<RefCell<State>>) {
    let s = state.borrow();
    if let Some(&(surah, _)) = s.page_last.get(s.page.saturating_sub(1) as usize)
        && surah > 0
    {
        ui.set_current_surah(surah as i32);
    }
}
fn image_geometry(ui: &ReaderWindow) -> [f32; 8] {
    [
        ui.get_image_x(),
        ui.get_image_y(),
        ui.get_image_w(),
        ui.get_image_h(),
        ui.get_canvas_x(),
        ui.get_canvas_y(),
        ui.get_canvas_w(),
        ui.get_canvas_h(),
    ]
}

// Route an unpressed pointer through Slint's actual hit testing and TouchArea.
// Calling hover-moved directly cannot detect a broken pointer-event hookup.
fn qa_hover_pointer(ui: &ReaderWindow, x: f32, y: f32) {
    ui.set_pointer_hover_enabled(true);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
            position: slint::LogicalPosition::new(
                ui.get_canvas_x() + ui.get_image_x() + x,
                ui.get_canvas_y() + ui.get_image_y() + y,
            ),
        });
    ui.set_pointer_hover_enabled(false);
}

fn qa_leave_pointer(ui: &ReaderWindow) {
    ui.set_pointer_hover_enabled(true);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::PointerExited);
}

fn qa_corner_pointer(ui: &ReaderWindow, progress: f32, action: u8) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(
        ui.get_canvas_x()
            + ui.get_image_x()
            + 6.
            + progress * ui.get_image_w() * if ui.get_turn_single() { 2. } else { 1. },
        ui.get_canvas_y() + ui.get_image_y() + 12.,
    );
    ui.window().dispatch_event(match action {
        0 => WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        },
        1 => WindowEvent::PointerMoved { position },
        _ => WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        },
    });
}

const MAXIMIZED_P95_BUDGET_MS: f64 = 25.;

/// How far a turn has travelled this long after its first visible movement.
fn progress_after(samples: &[f32], intervals: &[f64], after_ms: f64) -> f32 {
    let mut elapsed = 0.;
    for (index, interval) in intervals.iter().enumerate() {
        if samples.get(index).is_some_and(|progress| *progress > 0.) {
            elapsed += interval;
        }
        if elapsed >= after_ms {
            return samples.get(index + 1).copied().unwrap_or(0.);
        }
    }
    0.
}

// Exercise the actual Slint texture clips against the independent native
// polygon oracle. Flat diagnostic faces expose premature or missing reveals.
fn qa_fold_faces(ui: &ReaderWindow, output: &Path) -> Result<()> {
    let saved = (
        ui.get_book_image(),
        ui.get_previous_book(),
        ui.get_next_book(),
        ui.get_turn_single(),
        ui.get_turn_direction(),
        ui.get_turn_top(),
    );
    let old = slint::Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        &[180u8, 40, 40, 255],
        1,
        1,
    ));
    let new = slint::Image::from_rgba8(SharedPixelBuffer::clone_from_slice(
        &[40u8, 180, 80, 255],
        1,
        1,
    ));
    ui.set_fold_shading(false);
    ui.set_book_image(old.clone());
    ui.set_previous_book(old);
    ui.set_next_book(new);
    let w = ui.get_image_w();
    let h = ui.get_image_h();
    let scale = ui.window().scale_factor();
    let ox = ui.get_canvas_x() + ui.get_image_x();
    let oy = ui.get_canvas_y() + ui.get_image_y();
    let contains = |poly: &[(f32, f32)], x: f32, y: f32| -> (bool, f32) {
        let mut positive = false;
        let mut negative = false;
        let mut edge = f32::MAX;
        for (a, b) in poly
            .iter()
            .zip(poly.iter().cycle().skip(1))
            .take(poly.len())
        {
            let dx = b.0 - a.0;
            let dy = b.1 - a.1;
            let cross = dx * (y - a.1) - dy * (x - a.0);
            positive |= cross > 0.01;
            negative |= cross < -0.01;
            edge = edge.min(cross.abs() / dx.hypot(dy).max(0.001));
        }
        (poly.len() >= 3 && !(positive && negative), edge)
    };
    let mut samples = 0;
    for single in [false, true] {
        for direction in [-1, 1] {
            for top in [false, true] {
                ui.set_turn_single(single);
                ui.set_turn_direction(direction);
                ui.set_turn_top(top);
                let leaf = app_core::Rect {
                    x: if single || direction > 0 { 0. } else { w / 2. },
                    y: 0.,
                    w: if single { w } else { w / 2. },
                    h,
                };
                for progress in [0.25, 0.5, 0.75, 1.] {
                    ui.set_drag_progress(progress);
                    let scene = page_animation::fold_scene(w, h, single, direction, progress, top);
                    if (ui.get_fold_plane_x() - scene.plane[0]).abs() > 0.001 {
                        return Err("Fold geometry lagged behind the current pointer frame".into());
                    }
                    let paper = page_turn::paper(leaf, direction, progress, top);
                    let pixels = ui.window().take_snapshot()?;
                    if progress == 0.5 {
                        png(
                            &output.join(format!("fold-oracle-{single}-{direction}-{top}.png")),
                            pixels.as_bytes(),
                            pixels.width(),
                            pixels.height(),
                        )?;
                    }
                    let mut mismatches = 0;
                    for row in 1..20 {
                        for col in 1..24 {
                            let x = col as f32 * w / 24.;
                            let y = row as f32 * h / 20.;
                            let (retained, retained_edge) = contains(&paper.retained, x, y);
                            let (reverse, reverse_edge) = contains(&paper.reverse, x, y);
                            let angle = scene.plane[2].to_radians();
                            let crease = ((x - scene.plane[0]) * (-angle.sin())
                                + (y - scene.plane[1]) * angle.cos())
                            .abs();
                            if crease < 20.
                                || retained_edge < 3.
                                || reverse_edge < 3.
                                || (x - w / 2.).abs() < 3.
                            {
                                continue;
                            }
                            let lifted = x > leaf.x && x < leaf.x + leaf.w && !retained;
                            let expected = if reverse || lifted {
                                [40u8, 180, 80]
                            } else {
                                [180u8, 40, 40]
                            };
                            let px = ((ox + x) * scale).floor() as u32;
                            let py = ((oy + y) * scale).floor() as u32;
                            let i = ((py * pixels.width() + px) * 4) as usize;
                            samples += 1;
                            if (0..3).any(|c| pixels.as_bytes()[i + c].abs_diff(expected[c]) > 8) {
                                mismatches += 1;
                            }
                        }
                    }
                    if mismatches > 0 {
                        return Err(format!("Fold texture reveal disagrees with native polygons: single={single}, direction={direction}, top={top}, progress={progress}, mismatches={mismatches}").into());
                    }
                }
            }
        }
    }
    ui.set_book_image(saved.0);
    ui.set_previous_book(saved.1);
    ui.set_next_book(saved.2);
    ui.set_turn_single(saved.3);
    ui.set_turn_direction(saved.4);
    ui.set_turn_top(saved.5);
    ui.set_drag_progress(0.);
    ui.set_fold_shading(true);
    json_file(
        &output.join("fold-faces-qa.json"),
        &json!({"passed":true,"samples":samples,"frames":32,"nativePolygonOracle":true,"bothDirections":true,"topAndBottom":true,"singleAndSpread":true}),
    )?;
    Ok(())
}

fn qa_caption_click(ui: &ReaderWindow, from_right: f32) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let position = slint::LogicalPosition::new(
        ui.window().size().width as f32 / ui.window().scale_factor() - from_right,
        14.,
    );
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
}

fn qa_named_snapshot(ui: &ReaderWindow, output: &Path, name: &str) -> Result<()> {
    let pixels = ui.window().take_snapshot()?;
    png(
        &output.join(format!("{name}.png")),
        pixels.as_bytes(),
        pixels.width(),
        pixels.height(),
    )
}

fn qa_search_key(ui: &ReaderWindow, key: slint::platform::Key) {
    use slint::platform::WindowEvent;
    let text: slint::SharedString = key.into();
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}

fn qa_chrome_geometry(ui: &ReaderWindow) -> Result<Value> {
    let width = ui.window().size().width as f32 / ui.window().scale_factor();
    let height = ui.get_titlebar_height();
    let brand_x = ui.get_brand_x();
    let brand_w = ui.get_brand_w();
    let nav_x = ui.get_nav_x();
    let nav_w = ui.get_nav_w();
    let brand_end = brand_x + brand_w;
    let nav_end = nav_x + nav_w;
    // macOS: the system's traffic lights sit left of the brand, and there
    // are no app caption buttons on the right (only a 12 px margin).
    let native = ui.get_native_titlebar();
    let caption_start = width - if native { 12. } else { 132. };
    let brand_range = if native { 70.0..=82.0 } else { 4.0..=12.0 };
    if (height - 28.).abs() > 0.5
        || !brand_range.contains(&brand_x)
        || !(100.0..=200.0).contains(&brand_w)
        || ui.get_nav_count() != 3
        || nav_x < brand_end + 3.
        || nav_end > caption_start + 1.
        || !(220.0..=400.0).contains(&nav_w)
    {
        return Err(format!(
            "Title-bar controls overlap or escaped their bounds: height={height}, brand=({brand_x},{brand_w}), nav=({nav_x},{nav_w}), width={width}"
        ).into());
    }
    if (!ui.get_arabic() && nav_x - brand_end > 24.)
        || (ui.get_arabic() && caption_start - nav_end > 24.)
    {
        return Err("Title-bar navigation did not follow the interface language".into());
    }
    Ok(json!({
        "arabic":ui.get_arabic(),"titlebarHeight":height,
        "brandX":brand_x,"brandWidth":brand_w,"navigationX":nav_x,
        "navigationWidth":nav_w,"navigationCount":ui.get_nav_count(),
        "brandOnLeft":true,"nonoverlapping":true,
        "navigationSide":if ui.get_arabic() {"right"} else {"left"}
    }))
}

struct Qa {
    turns_before_study: u64,
    output: PathBuf,
    began: Instant,
    index: usize,
    phase: u32,
    since: Instant,
    records: Vec<Value>,
    chrome_records: Vec<Value>,
    /// The page size before the Recite bar opened.
    recite_canvas: (f32, f32),
    unchanged: (i32, u64, [f32; 8]),
    expected_selection: Option<(u32, u32)>,
    expected_search_id: i32,
    before_drag: Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>,
    software_rendering: bool,
    maximized_frames: Vec<f64>,
    maximized_turns: u32,
    maximized_start_page: u32,
    fast_start_progress: f32,
    swipe: swipe::Swipe,
    shaded_turns: u32,
    done: bool,
}
impl Qa {
    fn step(
        &mut self,
        ui: &ReaderWindow,
        state: &Rc<RefCell<State>>,
        queue: &Arc<Queue>,
    ) -> Result<bool> {
        if self.began.elapsed() > Duration::from_secs(120) {
            return Err(format!("Reading prototype QA exceeded 120 seconds at index {} phase {}; probe={:?}; panel={}; hoverRects={}", self.index, self.phase, state.borrow().probe, ui.get_panel(), ui.get_hover_rects().row_count()).into());
        }
        if self.index == 8 {
            match self.phase {
                0 => {
                    ui.set_panel("".into());
                    ui.set_single_page(false);
                    ui.set_contextual(false);
                    ui.set_motion_enabled(true);
                    ui.window().set_size(slint::LogicalSize::new(780., 540.));
                    set_page(ui, state, queue, 319, None);
                    self.phase = 100;
                    self.since = Instant::now();
                }
                100 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(400) =>
                {
                    ui.invoke_navigate(1);
                    self.phase = 101;
                    self.since = Instant::now();
                }
                101 if state.borrow().motion_progress > 0.15 && ui.get_render_busy() => {
                    let pixels = ui.window().take_snapshot()?;
                    png(
                        &self.output.join("page-fold.png"),
                        pixels.as_bytes(),
                        pixels.width(),
                        pixels.height(),
                    )?;
                    self.phase = 102;
                }
                101 | 102
                    if !ui.get_render_busy()
                        && self.since.elapsed() > Duration::from_millis(400) =>
                {
                    let s = state.borrow();
                    let expected_page = app_core::destination(
                        319,
                        1,
                        s.last["singlePage"].as_bool().unwrap_or(false),
                    );
                    let intermediates = s
                        .turn_progress_samples
                        .iter()
                        .filter(|p| **p > 0.01 && **p < 0.99)
                        .count();
                    if s.turn_redraw_intervals.len() < 3
                        || intermediates < 3
                        || ui.get_rendered_page() as u32 != expected_page
                    {
                        return Err(format!("Native page turn failed: landed={}, expected={expected_page}, intermediateRedraws={intermediates}, redrawIntervalsMs={:?}, progressSamples={:?}, turnRunning={}, monitorMillihertz={:?}", ui.get_rendered_page(), s.turn_redraw_intervals, s.turn_progress_samples, ui.get_turn_running(), s.turn_monitor_millihertz).into());
                    }
                    drop(s);
                    json_file(
                        &self.output.join("motion-qa.json"),
                        &json!({"passed":true,"applicationRedraws":state.borrow().turn_redraw_intervals.len()+1,"redrawIntervalsMs":state.borrow().turn_redraw_intervals,"progressSamples":state.borrow().turn_progress_samples,"monitorRefreshMillihertz":state.borrow().turn_monitor_millihertz,"perFrameWorkerCompositions":0,"retainedNativeTextures":2,"clock":if cfg!(target_os = "macos") && !self.software_rendering {"First automatic GPU turn uses bounded Slint timer steps; later turns use the declarative animation"} else {"Slint declarative animation, monitor-aware Winit redraw throttle"},"scope":if cfg!(target_os = "macos") {"Slint timer samples on the main thread"} else {"Application redraw requests, not measured monitor presentation FPS"}}),
                    )?;
                    self.maximized_start_page = state.borrow().page;
                    ui.window()
                        .with_winit_window(|window| window.set_maximized(true));
                    self.phase = 9301;
                    self.since = Instant::now();
                }
                // Motion at reading size, with nothing else interrupting the
                // frames. This is the case a small window cannot reveal.
                9301 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(900) =>
                {
                    self.maximized_frames.clear();
                    self.maximized_turns = 0;
                    ui.invoke_navigate(1);
                    self.phase = 9302;
                    self.since = Instant::now();
                }
                9302 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(100) =>
                {
                    let s = state.borrow();
                    self.maximized_frames
                        .extend(s.turn_redraw_intervals.iter().skip(1));
                    if self.maximized_turns == 0 {
                        self.fast_start_progress =
                            progress_after(&s.turn_progress_samples, &s.turn_redraw_intervals, 40.);
                    }
                    drop(s);
                    self.maximized_turns += 1;
                    if self.maximized_turns < 8 {
                        ui.invoke_navigate(1);
                        self.since = Instant::now();
                    } else {
                        let mut frames = self.maximized_frames.clone();
                        frames.sort_by(f64::total_cmp);
                        let at = |share: f64| {
                            frames
                                .get(
                                    ((frames.len() as f64 * share) as usize)
                                        .min(frames.len().saturating_sub(1)),
                                )
                                .copied()
                                .unwrap_or(f64::MAX)
                        };
                        let (median, p95) = (at(0.5), at(0.95));
                        let size = ui.window().size();
                        let passed = frames.len() >= 16
                            && p95 <= MAXIMIZED_P95_BUDGET_MS
                            && self.fast_start_progress >= 0.2;
                        json_file(
                            &self.output.join("maximized-motion-qa.json"),
                            &json!({"passed":passed,"enforced":!self.software_rendering && !cfg!(target_os = "macos"),"renderer":if self.software_rendering {"skia-software"} else {"skia"},"window":[size.width,size.height],"turns":self.maximized_turns,"frames":frames.len(),"medianFrameMs":median,"p95FrameMs":p95,"p95BudgetMs":MAXIMIZED_P95_BUDGET_MS,"progressAfter40Ms":self.fast_start_progress,"monitorRefreshMillihertz":state.borrow().turn_monitor_millihertz,"scope":"Application redraw requests, not measured monitor presentation FPS"}),
                        )?;
                        if !passed && !self.software_rendering && !cfg!(target_os = "macos") {
                            return Err(format!("Maximized page turn missed its budget: frames={}, medianMs={median}, p95Ms={p95}, progressAfter40Ms={}", frames.len(), self.fast_start_progress).into());
                        }
                        self.phase = 9303;
                        self.since = Instant::now();
                    }
                }
                // Held mid-turn in both directions, so the paper shading can be inspected.
                9303 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(500) =>
                {
                    if self.shaded_turns < 2 {
                        ui.invoke_begin_page_drag(if self.shaded_turns == 0 { 1 } else { -1 });
                        ui.set_drag_progress(0.45);
                        self.phase = 9304;
                    } else {
                        ui.window()
                            .with_winit_window(|window| window.set_maximized(false));
                        ui.window().set_size(slint::LogicalSize::new(780., 540.));
                        set_page(ui, state, queue, self.maximized_start_page, None);
                        self.phase = 9305;
                        self.since = Instant::now();
                    }
                }
                9304 if ui.get_turn_running() && ui.get_drag_active() && !ui.get_turn_priming() => {
                    let pixels = ui.window().take_snapshot()?;
                    png(
                        &self
                            .output
                            .join(format!("page-turn-shaded-{}.png", self.shaded_turns)),
                        pixels.as_bytes(),
                        pixels.width(),
                        pixels.height(),
                    )?;
                    ui.invoke_end_page_drag(false);
                    self.shaded_turns += 1;
                    self.phase = 9303;
                    self.since = Instant::now();
                }
                9305 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(500) =>
                {
                    ui.set_theme(if ui.get_theme() == 0 { 1 } else { 0 });
                    self.phase = 110;
                    self.since = Instant::now();
                }
                110 if ui.get_theme_fade() > 0.2 && ui.get_theme_fade() < 0.8 => {
                    let pixels = ui.window().take_snapshot()?;
                    png(
                        &self.output.join("theme-transition.png"),
                        pixels.as_bytes(),
                        pixels.width(),
                        pixels.height(),
                    )?;
                    self.phase = 111;
                }
                110 | 111
                    if !ui.get_render_busy()
                        && self.since.elapsed() > Duration::from_millis(400) =>
                {
                    if self.phase != 111
                        || ui.get_presented_theme() != ui.get_theme()
                        || ui.get_theme_fade() != 0.
                    {
                        return Err("Theme transition did not present and settle".into());
                    }
                    json_file(
                        &self.output.join("theme-qa.json"),
                        &json!({"passed":true,"fade":"GPU crossfade of the retained page with the interface colours"}),
                    )?;
                    ui.invoke_fullscreen_requested();
                    self.phase = 103;
                    self.since = Instant::now();
                }

                103 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(500) =>
                {
                    let full = ui
                        .window()
                        .with_winit_window(|w| w.fullscreen().is_some())
                        .unwrap_or(false);
                    if !full || !ui.get_fullscreen() {
                        return Err("Fullscreen callback did not enter native fullscreen".into());
                    }
                    let pixels = ui.window().take_snapshot()?;
                    png(
                        &self.output.join("fullscreen.png"),
                        pixels.as_bytes(),
                        pixels.width(),
                        pixels.height(),
                    )?;
                    ui.invoke_fullscreen_requested();
                    self.phase = 104;
                    self.since = Instant::now();
                }
                104 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(500) =>
                {
                    if ui
                        .window()
                        .with_winit_window(|w| w.fullscreen().is_some())
                        .unwrap_or(true)
                        || ui.get_fullscreen()
                    {
                        return Err("Fullscreen exit did not restore native window".into());
                    }
                    window_icon().ok_or("Missing embedded application icon")?;
                    json_file(
                        &self.output.join("window-qa.json"),
                        &json!({"passed":true,"nativeFullscreenEnterExit":true,"embeddedIconReadable":true}),
                    )?;
                    self.phase = 120;
                    self.since = Instant::now();
                }
                120 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(150) =>
                {
                    let s = state.borrow();
                    let probe = s.probe.ok_or("Missing native hover probe")?;
                    self.unchanged = (s.committed, s.render_count, image_geometry(ui));
                    drop(s);
                    qa_hover_pointer(ui, probe.0, probe.1);
                    self.phase = 121;
                    self.since = Instant::now();
                }
                121 if ui.get_hover_rects().row_count() > 0 => {
                    let s = state.borrow();
                    if self.unchanged != (s.committed, s.render_count, image_geometry(ui)) {
                        return Err("Hover unexpectedly rerendered or moved the book".into());
                    }
                    let probe = s.probe.ok_or("Missing hover probe")?;
                    let regions = ui.get_hover_rects();
                    if !(0..regions.row_count())
                        .filter_map(|i| regions.row_data(i))
                        .any(|r| {
                            probe.0 >= r.x - 4.
                                && probe.0 <= r.x + r.w + 4.
                                && probe.1 >= r.y - 4.
                                && probe.1 <= r.y + r.h + 4.
                        })
                    {
                        return Err("Hover highlight did not cover the native hit probe".into());
                    }
                    drop(s);
                    let capture = ui.window().take_snapshot()?;
                    png(
                        &self.output.join("hover-highlight.png"),
                        capture.as_bytes(),
                        capture.width(),
                        capture.height(),
                    )?;
                    qa_leave_pointer(ui);
                    self.phase = 122;
                    self.since = Instant::now();
                }
                122 if self.since.elapsed() > Duration::from_millis(200) => {
                    ui.set_pointer_hover_enabled(false);
                    let s = state.borrow();
                    if ui.get_hover_rects().row_count() != 0
                        || self.unchanged != (s.committed, s.render_count, image_geometry(ui))
                    {
                        return Err("Hover did not clear on leave without rerendering".into());
                    }
                    drop(s);
                    json_file(
                        &self.output.join("hover-qa.json"),
                        &json!({"passed":true,"nativeProbeCovered":true,"leaveClears":true,"nativeRerenders":0,"slintPointerRouting":true,"noButtonPressed":true}),
                    )?;
                    let probe = state.borrow().probe.ok_or("Missing listen hover probe")?;
                    let width = ui.window().size().width as f32 / ui.window().scale_factor();
                    // Put the panel on the opposite side of this authoritative
                    // probe so it tests exposed Quran rather than a control.
                    ui.set_arabic(ui.get_canvas_x() + ui.get_image_x() + probe.0 < width / 2.);
                    ui.set_panel("listen".into());
                    self.phase = 140;
                    self.since = Instant::now();
                }
                140 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(350) =>
                {
                    let s = state.borrow();
                    let probe = s.probe.ok_or("Missing settled listen hover probe")?;
                    self.unchanged = (s.committed, s.render_count, image_geometry(ui));
                    drop(s);
                    qa_hover_pointer(ui, probe.0, probe.1);
                    self.phase = 141;
                    self.since = Instant::now();
                }
                141 if ui.get_hover_rects().row_count() > 0 => {
                    let s = state.borrow();
                    if self.unchanged != (s.committed, s.render_count, image_geometry(ui))
                        || ui.get_panel() != "listen"
                    {
                        return Err(
                            "Hover beside listening settings rerendered or moved the book".into(),
                        );
                    }
                    drop(s);
                    json_file(
                        &self.output.join("hover-listen-qa.json"),
                        &json!({"passed":true,"visibleQuranBesideListen":true,"slintPointerRouting":true,"noButtonPressed":true,"nativeRerenders":0}),
                    )?;
                    ui.invoke_hover_left();
                    ui.set_panel("".into());
                    ui.set_arabic(true);
                    self.unchanged.0 = state.borrow().committed;
                    ui.set_contextual(true);
                    ui.invoke_preferences_changed();
                    self.phase = 123;
                    self.since = Instant::now();
                }
                123..=125
                    if !ui.get_render_busy()
                        && state.borrow().committed != self.unchanged.0
                        && self.since.elapsed() > Duration::from_millis(200) =>
                {
                    let s = state.borrow();
                    let expected = self.phase != 124;
                    if s.probe.is_none()
                        || s.requested.is_none_or(|v| v.style.contextual != expected)
                    {
                        return Err(
                            "Contextual toggle did not complete with a valid native hit probe"
                                .into(),
                        );
                    }
                    self.unchanged.0 = s.committed;
                    drop(s);
                    if self.phase == 125 {
                        json_file(
                            &self.output.join("contextual-qa.json"),
                            &json!({"passed":true,"sequence":[true,false,true],"nativeHitProbes":true,"scope":"Render completion and original hit probes; not a visual certification"}),
                        )?;
                        ui.set_panel("search".into());
                        ui.set_search_query("2:255".into());
                        ui.invoke_search("2:255".into());
                        self.expected_search_id = state.borrow().search_id;
                        self.phase = 126;
                        self.since = Instant::now();
                    } else {
                        ui.set_contextual(self.phase == 124);
                        ui.invoke_preferences_changed();
                        self.phase += 1;
                        self.since = Instant::now();
                    }
                }
                126 if state.borrow().search_completed_id == Some(self.expected_search_id)
                    && !ui.get_search_busy() =>
                {
                    if ui.get_results().row_count() == 0 {
                        return Err("Verse search did not display results".into());
                    }
                    let previous_rows = ui.get_results();
                    // Simulate a failing subsequent worker search while old rows exist.
                    ui.invoke_search("2:255".into());
                    let id = state.borrow().search_id;
                    apply_output(
                        ui,
                        state,
                        queue,
                        Output::Search(id, Err("QA search failure".into())),
                    );
                    if ui.get_results().row_count() != 0
                        || ui.get_search_status().is_empty()
                        || ui.invoke_choose_result(0)
                        || ui.get_panel() != "search"
                    {
                        return Err("Search failure left stale actionable results".into());
                    }
                    // Oversized input cancels the pending search and must be equally safe.
                    // Restore the real prior rows so the test detects a failure to clear them.
                    ui.set_results(previous_rows);
                    ui.invoke_search("x".repeat(257).into());
                    if ui.get_results().row_count() != 0
                        || ui.get_search_busy()
                        || ui.get_search_status().is_empty()
                        || ui.invoke_choose_result(0)
                        || ui.get_panel() != "search"
                    {
                        return Err("Oversized search left stale actionable results".into());
                    }
                    // A common word: the panel shows 80 rows, the full count, and Show more.
                    ui.set_search_query("الله".into());
                    ui.invoke_search("الله".into());
                    self.expected_search_id = state.borrow().search_id;
                    self.phase = 9126;
                }
                9126 if state.borrow().search_completed_id == Some(self.expected_search_id)
                    && !ui.get_search_busy() =>
                {
                    let total = ui.get_result_total();
                    let shown = ui.get_results().row_count();
                    if shown != RESULT_PAGE
                        || total as usize != state.borrow().hits.len()
                        || total <= 1000
                    {
                        return Err(format!(
                            "Text search showed {shown} of {total} results instead of {RESULT_PAGE}"
                        )
                        .into());
                    }
                    ui.invoke_show_more_results();
                    let next = ui.get_results().row_data(2 * RESULT_PAGE - 1);
                    let hit = state.borrow().hits.get(2 * RESULT_PAGE - 1).cloned();
                    if ui.get_results().row_count() != 2 * RESULT_PAGE
                        || next
                            .zip(hit)
                            .is_none_or(|(row, hit)| row.title != hit.title.as_str())
                    {
                        return Err("Show more did not add the next results".into());
                    }
                    ui.set_search_query("2:255".into());
                    ui.invoke_search("2:255".into());
                    self.expected_search_id = state.borrow().search_id;
                    self.phase = 129;
                }
                129 if state.borrow().search_completed_id == Some(self.expected_search_id)
                    && !ui.get_search_busy() =>
                {
                    let index = state
                        .borrow()
                        .hits
                        .iter()
                        .position(|hit| hit.key == Some((2, 255)))
                        .ok_or("Verse search did not expose 2:255")?;
                    if !ui.invoke_choose_result(index as i32) {
                        return Err("Valid search result was rejected".into());
                    }
                    // A search result only highlights its verse for a while; it
                    // must not open the tafsir by itself.
                    if state.borrow().quiet_selection != Some((2, 255)) {
                        return Err("Search result did not highlight 2:255".into());
                    }
                    // Then open its tafsir the way tapping the highlighted verse
                    // does (PickKind::Study).
                    state.borrow_mut().quiet_selection = None;
                    ui.set_panel("study".into());
                    self.phase = 127;
                    self.since = Instant::now();
                }
                127 if !ui.get_render_busy()
                    && state.borrow().selection == Some((2, 255))
                    && state.borrow().committed == state.borrow().generation
                    && ui.get_panel() == "study"
                    && !ui.get_study_body().is_empty()
                    && self.since.elapsed() > Duration::from_millis(250) =>
                {
                    self.unchanged.0 = state.borrow().committed;
                    ui.set_context_open(true);
                    ui.set_contextual(!ui.get_contextual());
                    ui.invoke_preferences_changed();
                    self.phase = 128;
                    self.since = Instant::now();
                }
                128 if !ui.get_render_busy()
                    && state.borrow().committed == state.borrow().generation
                    && state.borrow().committed != self.unchanged.0
                    && self.since.elapsed() > Duration::from_millis(250) =>
                {
                    if ui.get_context_open()
                        || ui.get_panel() != "study"
                        || state.borrow().selection != Some((2, 255))
                    {
                        return Err(
                            "Search-to-study or context cancellation failed during rerender".into(),
                        );
                    }
                    json_file(
                        &self.output.join("search-study-qa.json"),
                        &json!({"passed":true,"selectedVerse":"2:255","studyOpened":true,"rerenderClosedContext":true,"searchFailureClearsResults":true,"oversizedQueryClearsResults":true,"invalidSelectionRejected":true}),
                    )?;
                    set_page(ui, state, queue, 319, None);
                    self.phase = 150;
                    self.since = Instant::now();
                }
                150 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(350) =>
                {
                    self.expected_search_id = app_core::destination(
                        state.borrow().page,
                        1,
                        state.borrow().last["singlePage"].as_bool().unwrap_or(false),
                    ) as i32;
                    if !state
                        .borrow()
                        .prefetched_pages
                        .contains(&(self.expected_search_id as u32))
                    {
                        return Ok(false);
                    }
                    if state.borrow().prefetch_bytes > page_cache::MAX_BYTES {
                        return Err("Adjacent cache exceeded its pixel budget".into());
                    }
                    self.before_drag = Some(ui.window().take_snapshot()?);
                    qa_corner_pointer(ui, 0., 0);
                    self.phase = 151;
                }
                151 if ui.get_turn_running() && ui.get_drag_active() && !ui.get_turn_priming() => {
                    if state.borrow().last["prefetched"] != true {
                        return Err(
                            "A ready adjacent page was rendered again instead of reused".into()
                        );
                    }
                    json_file(
                        &self.output.join("prefetch-qa.json"),
                        &json!({"passed":true,"cacheHit":true,"pixelBudget":page_cache::MAX_BYTES,"nativeHitMapPreservedWhilePreparing":true,"primedBeforeMotion":state.borrow().primed_turns > 0}),
                    )?;
                    let baseline = self.before_drag.as_ref().ok_or("Missing drag baseline")?;
                    let now = ui.window().take_snapshot()?;
                    let scale = ui.window().scale_factor();
                    let x = ((ui.get_canvas_x() + ui.get_image_x()) * scale).round() as u32;
                    let y = ((ui.get_canvas_y() + ui.get_image_y()) * scale).round() as u32;
                    let w = (ui.get_image_w() * scale).floor() as u32;
                    let h = (ui.get_image_h() * scale).floor() as u32;
                    let mut changed = 0;
                    let mut first = None;
                    for row in y..(y + h).min(now.height()) {
                        for col in x..(x + w).min(now.width()) {
                            let i = ((row * now.width() + col) * 4) as usize;
                            // A step of one or two shades is renderer rounding
                            // (the Mac's corner pixel), not a visible change.
                            let differs = now.as_bytes()[i..i + 4]
                                .iter()
                                .zip(&baseline.as_bytes()[i..i + 4])
                                .any(|(a, b)| a.abs_diff(*b) > 2);
                            if differs {
                                changed += 1;
                                first.get_or_insert((
                                    col,
                                    row,
                                    baseline.as_bytes()[i..i + 4].to_vec(),
                                    now.as_bytes()[i..i + 4].to_vec(),
                                ));
                            }
                        }
                    }
                    if changed != 0 {
                        // Keep both frames, so the change can be seen.
                        for (name, shot) in
                            [("drag-baseline.png", baseline), ("drag-primed.png", &now)]
                        {
                            // Best effort: never hide the real failure.
                            let _ = png(
                                &self.output.join(name),
                                shot.as_bytes(),
                                shot.width(),
                                shot.height(),
                            );
                        }
                        return Err(format!(
                            "Before a drag moved, {changed} visible page pixels changed; first (x, y, before, now)={first:?}; imageOrigin=({x}, {y}); imageSize=({w}, {h}); progress={}; dragProgress={}; image=[{}, {}, {}, {}]",
                            ui.get_turn_progress(), ui.get_drag_progress(), ui.get_image_x(), ui.get_image_y(), ui.get_image_w(), ui.get_image_h()
                        )
                        .into());
                    }
                    png(
                        &self.output.join("drag-before-move.png"),
                        now.as_bytes(),
                        now.width(),
                        now.height(),
                    )?;
                    qa_corner_pointer(ui, 0.03, 1);
                    let lifted = ui.window().take_snapshot()?;
                    // A small corner lift must leave the far side readable
                    // with its original page, in both narrow and spread views.
                    for row in y + h / 5..(y + h * 4 / 5).min(lifted.height()) {
                        for col in x + w * 3 / 5..(x + w * 9 / 10).min(lifted.width()) {
                            let i = ((row * lifted.width() + col) * 4) as usize;
                            if lifted.as_bytes()[i..i + 4] != baseline.as_bytes()[i..i + 4] {
                                return Err(
                                    "The far page changed before the fold reached it".into()
                                );
                            }
                        }
                    }
                    png(
                        &self.output.join("drag-small-lift.png"),
                        lifted.as_bytes(),
                        lifted.width(),
                        lifted.height(),
                    )?;
                    qa_fold_faces(ui, &self.output)?;
                    qa_corner_pointer(ui, 1., 1);
                    let held = ui.window().take_snapshot()?;
                    png(
                        &self.output.join("drag-fully-open.png"),
                        held.as_bytes(),
                        held.width(),
                        held.height(),
                    )?;
                    let target = ui
                        .get_next_book()
                        .to_rgba8()
                        .ok_or("Missing destination pixels")?;
                    let mut mismatched = 0;
                    let mut sampled = 0;
                    for row in (y + 4..(y + h - 4).min(held.height())).step_by(3) {
                        for col in (x + 4..(x + w - 4).min(held.width())).step_by(3) {
                            let tx = (((col - x) as f32 / (ui.get_image_w() * scale))
                                * target.width() as f32)
                                as u32;
                            let ty = (((row - y) as f32 / (ui.get_image_h() * scale))
                                * target.height() as f32)
                                as u32;
                            let i = ((row * held.width() + col) * 4) as usize;
                            let j = ((ty.min(target.height() - 1) * target.width()
                                + tx.min(target.width() - 1))
                                * 4) as usize;
                            sampled += 1;
                            if (0..3).any(|c| {
                                held.as_bytes()[i + c].abs_diff(target.as_bytes()[j + c]) > 24
                            }) {
                                mismatched += 1;
                            }
                        }
                    }
                    if mismatched * 100 > sampled * 3 {
                        return Err(format!("Held fully opened page differs from its destination: {mismatched}/{sampled}").into());
                    }
                    qa_corner_pointer(ui, 1., 2);
                    self.phase = 152;
                }
                152 if !ui.get_render_busy() => {
                    if state.borrow().page != self.expected_search_id as u32 || ui.get_drag_active()
                    {
                        return Err("Corner drag did not commit the destination spread".into());
                    }
                    qa_corner_pointer(ui, 0., 0);
                    self.phase = 153;
                }
                153 if ui.get_turn_running() && ui.get_drag_active() => {
                    qa_corner_pointer(ui, 0.12, 1);
                    qa_corner_pointer(ui, 0.12, 2);
                    self.phase = 154;
                }
                154 if !ui.get_render_busy() => {
                    if state.borrow().page != self.expected_search_id as u32
                        || ui.get_drag_active()
                        || ui.get_drag_canceling()
                    {
                        return Err("Short corner drag did not restore the original spread".into());
                    }
                    self.unchanged.0 = state.borrow().render_count as i32;
                    let visible = if state.borrow().last["singlePage"].as_bool().unwrap_or(false) {
                        self.expected_search_id as u32
                    } else {
                        self.expected_search_id as u32 + 1
                    };
                    set_page(ui, state, queue, visible, None);
                    self.phase = 155;
                    self.since = Instant::now();
                }
                155 if self.since.elapsed() > Duration::from_millis(300) => {
                    if state.borrow().page != self.expected_search_id as u32
                        || state.borrow().render_count as i32 != self.unchanged.0
                        || ui.get_turn_running()
                    {
                        return Err(
                            "Navigation within the visible spread caused a page turn".into()
                        );
                    }
                    self.expected_search_id = app_core::destination(
                        state.borrow().page,
                        1,
                        state.borrow().last["singlePage"].as_bool().unwrap_or(false),
                    ) as i32;
                    let position = slint::LogicalPosition::new(
                        ui.get_canvas_x() + ui.get_image_x() + 6.,
                        ui.get_canvas_y() + ui.get_image_y() + ui.get_image_h() / 2.,
                    );
                    ui.window()
                        .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                            position,
                            button: slint::platform::PointerEventButton::Left,
                        });
                    ui.window()
                        .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                            position,
                            button: slint::platform::PointerEventButton::Left,
                        });
                    self.phase = 156;
                    self.since = Instant::now();
                }
                156 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(350) =>
                {
                    if state.borrow().page != self.expected_search_id as u32 {
                        return Err("Clicking the middle of the page edge did not turn it".into());
                    }
                    json_file(
                        &self.output.join("corner-drag-qa.json"),
                        &json!({"passed":true,"pointerRouting":true,"commit":true,"cancelRestoresOriginal":true,"visibleSpreadDoesNotTurn":true,"edgeClickTurns":true,"beforeMovementPixelChanges":0,"smallLiftKeepsFarPage":true,"heldFullDragShowsDestination":true,"twoPageLayout":!state.borrow().last["singlePage"].as_bool().unwrap_or(false),"destination":self.expected_search_id}),
                    )?;
                    qa_swipe(ui, &mut self.swipe, 0., winit::event::TouchPhase::Started);
                    qa_swipe(ui, &mut self.swipe, 15., winit::event::TouchPhase::Moved);
                    if !ui.get_drag_active() {
                        return Err("A two-finger swipe did not lift the page".into());
                    }
                    self.expected_search_id = app_core::destination(
                        self.expected_search_id as u32,
                        1,
                        state.borrow().last["singlePage"].as_bool().unwrap_or(false),
                    ) as i32;
                    self.phase = 157;
                    self.since = Instant::now();
                }
                157 if ui.get_turn_running() && !ui.get_turn_priming() => {
                    for _ in 0..14 {
                        qa_swipe(ui, &mut self.swipe, 15., winit::event::TouchPhase::Moved);
                    }
                    self.phase = 162;
                    self.since = Instant::now();
                }
                162 if self.since.elapsed() > Duration::from_millis(400) => {
                    if !(0.35..0.6).contains(&ui.get_drag_progress()) {
                        return Err("The page did not follow the fingers".into());
                    }
                    qa_swipe(ui, &mut self.swipe, 0., winit::event::TouchPhase::Ended);
                    self.phase = 158;
                }
                158 if !ui.get_render_busy() => {
                    if state.borrow().page != self.expected_search_id as u32 || ui.get_drag_active()
                    {
                        return Err("A two-finger swipe did not turn the page".into());
                    }
                    qa_swipe(ui, &mut self.swipe, 0., winit::event::TouchPhase::Started);
                    qa_swipe(ui, &mut self.swipe, 15., winit::event::TouchPhase::Moved);
                    self.phase = 159;
                    self.since = Instant::now();
                }
                159 if ui.get_turn_running()
                    && !ui.get_turn_priming()
                    && self.since.elapsed() > Duration::from_millis(250) =>
                {
                    qa_swipe(ui, &mut self.swipe, 0., winit::event::TouchPhase::Ended);
                    self.phase = 160;
                    self.since = Instant::now();
                }
                160 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(300) =>
                {
                    if state.borrow().page != self.expected_search_id as u32 || ui.get_drag_active()
                    {
                        return Err("A short two-finger swipe did not fall back".into());
                    }
                    // Windows: sideways scrolling without the fingers' landing.
                    swipe_scrolled(
                        ui,
                        &mut self.swipe,
                        winit::event::MouseScrollDelta::LineDelta(-2., 0.),
                        winit::event::TouchPhase::Moved,
                        1.,
                    );
                    self.phase = 161;
                    self.since = Instant::now();
                }
                161 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(600) =>
                {
                    let page = state.borrow().page;
                    if page >= self.expected_search_id as u32 {
                        return Err("Sideways scrolling did not turn the page back".into());
                    }
                    json_file(
                        &self.output.join("swipe-qa.json"),
                        &json!({"passed":true,"followsFingers":true,"turns":true,"shortSwipeFallsBack":true,"lineScrollTurnsBack":true}),
                    )?;
                    ui.set_panel("search".into());
                    self.phase = 170;
                    self.since = Instant::now();
                }
                170 if self.since.elapsed() > Duration::from_millis(220) => {
                    let _ = ui.get_side_reveal();
                    ui.set_panel("".into());
                    self.phase = 171;
                    self.since = Instant::now();
                }
                171 if self.since.elapsed() > Duration::from_millis(220) => {
                    if ui.get_side_reveal() > 0.01 {
                        return Err("Search did not finish closing".into());
                    }
                    ui.set_panel("study".into());
                    let x = ui.get_side_x();
                    let width = ui.window().size().width as f32 / ui.window().scale_factor();
                    if (ui.get_arabic() && x < width - 10.) || (!ui.get_arabic() && x > -300.) {
                        return Err(
                            format!("Tafsir started from a hidden central dialog: x={x}").into(),
                        );
                    }
                    let pixels = ui.window().take_snapshot()?;
                    png(
                        &self.output.join("tafsir-side-start.png"),
                        pixels.as_bytes(),
                        pixels.width(),
                        pixels.height(),
                    )?;
                    self.phase = 172;
                    self.since = Instant::now();
                }
                172 if self.since.elapsed() > Duration::from_millis(220)
                    && !ui.get_render_busy() =>
                {
                    if ui.get_side_reveal() < 0.99 {
                        return Err("Tafsir did not finish its side entrance".into());
                    }
                    json_file(
                        &self.output.join("tafsir-side-qa.json"),
                        &json!({"passed":true,"searchThenTafsirStartsAtEdge":true,"settlesAtSide":true}),
                    )?;
                    ui.set_panel("".into());
                    ui.set_onboarding_complete(false);
                    self.phase = 173;
                    self.since = Instant::now();
                }
                173 if self.since.elapsed() > Duration::from_millis(220)
                    && !ui.get_render_busy() =>
                {
                    let pixels = ui.window().take_snapshot()?;
                    png(
                        &self.output.join("onboarding.png"),
                        pixels.as_bytes(),
                        pixels.width(),
                        pixels.height(),
                    )?;
                    // macOS keeps its own traffic-light buttons (native-titlebar),
                    // so the app draws no caption buttons there to click.
                    if ui.get_native_titlebar() {
                        json_file(
                            &self.output.join("onboarding-window-qa.json"),
                            &json!({"passed":true,"skipped":"native title bar: the system draws the window buttons"}),
                        )?;
                        ui.set_onboarding_complete(true);
                        ui.set_arabic(false);
                        ui.set_panel("".into());
                        self.phase = 177;
                        self.since = Instant::now();
                        return Ok(false);
                    }
                    if ui
                        .window()
                        .with_winit_window(|w| w.is_maximized())
                        .unwrap_or(true)
                    {
                        return Err("Unexpected pre-test maximize".into());
                    }
                    qa_caption_click(ui, 66.);
                    self.phase = 174;
                    self.since = Instant::now();
                }
                174 if self.since.elapsed() > Duration::from_millis(350) => {
                    if !ui
                        .window()
                        .with_winit_window(|w| w.is_maximized())
                        .unwrap_or(false)
                        || ui.get_onboarding_complete()
                    {
                        return Err("Onboarding blocked the maximize caption".into());
                    }
                    qa_caption_click(ui, 66.);
                    self.phase = 175;
                    self.since = Instant::now();
                }
                175 if self.since.elapsed() > Duration::from_millis(350) => {
                    if ui
                        .window()
                        .with_winit_window(|w| w.is_maximized())
                        .unwrap_or(true)
                    {
                        return Err("Onboarding blocked restore".into());
                    }
                    qa_caption_click(ui, 110.);
                    self.phase = 176;
                    self.since = Instant::now();
                }
                176 if self.since.elapsed() > Duration::from_millis(350) => {
                    if !ui
                        .window()
                        .with_winit_window(|w| w.is_minimized().unwrap_or(false))
                        .unwrap_or(false)
                    {
                        return Err("Onboarding blocked the minimize caption".into());
                    }
                    ui.window().with_winit_window(|w| w.set_minimized(false));
                    json_file(
                        &self.output.join("onboarding-window-qa.json"),
                        &json!({"passed":true,"pointerDispatchedToCaptions":true,"maximized":true,"restored":true,"minimized":true,"introductionStayedOpen":!ui.get_onboarding_complete()}),
                    )?;
                    ui.set_onboarding_complete(true);
                    ui.set_arabic(false);
                    ui.set_panel("".into());
                    self.phase = 177;
                    self.since = Instant::now();
                }
                177 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(350) =>
                {
                    // Under a software scale override, Winit restores the OS-DPI
                    // physical size. Request physical pixels explicitly so this
                    // test really exercises a 780-DIP viewport at every scale.
                    let scale = ui.window().scale_factor();
                    ui.window().set_size(slint::PhysicalSize::new(
                        (780. * scale).round() as u32,
                        (540. * scale).round() as u32,
                    ));
                    self.phase = 180;
                    self.since = Instant::now();
                }
                180 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(350) =>
                {
                    let locale = if ui.get_arabic() { "ar" } else { "en" };
                    qa_named_snapshot(ui, &self.output, &format!("chrome-{locale}"))?;
                    self.chrome_records.push(qa_chrome_geometry(ui)?);
                    ui.set_search_query("".into());
                    ui.set_search_mode(0);
                    ui.invoke_open_search();
                    self.expected_search_id = state.borrow().search_id;
                    self.phase = 181;
                    self.since = Instant::now();
                }
                181 if !ui.get_render_busy()
                    && !ui.get_search_busy()
                    && state.borrow().search_completed_id == Some(self.expected_search_id)
                    && self.since.elapsed() > Duration::from_millis(300) =>
                {
                    let locale = if ui.get_arabic() { "ar" } else { "en" };
                    qa_named_snapshot(ui, &self.output, &format!("search-{locale}"))?;
                    if ui.get_panel() != "search" || ui.get_results().row_count() != 114 {
                        return Err("Search did not open with the complete surah list".into());
                    }
                    let field = ui.get_search_field_height();
                    let tabs = ui.get_search_tab_height();
                    let result = ui.get_search_result_height();
                    if !(36.0..=44.5).contains(&field)
                        || !(28.0..=40.0).contains(&tabs)
                        || !(48.0..=96.0).contains(&result)
                        || !ui.get_search_scroll_left()
                    {
                        return Err(format!(
                            "Search controls escaped their layout bounds: field={field}, tabs={tabs}, result={result}, leftScroll={}",
                            ui.get_search_scroll_left()
                        ).into());
                    }
                    let record = self
                        .chrome_records
                        .last_mut()
                        .ok_or("Missing chrome record")?;
                    record["search"] = json!({"surahRows":114,"fieldHeight":field,"tabHeight":tabs,"resultHeight":result,"separateLeftScrollGutter":true});
                    if ui.get_search_active_index() != -1 {
                        return Err("Search opened with a stale active result".into());
                    }
                    qa_search_key(ui, slint::platform::Key::DownArrow);
                    if ui.get_search_active_index() != 0 {
                        return Err("Search input did not receive the first Down key".into());
                    }
                    qa_search_key(ui, slint::platform::Key::DownArrow);
                    if ui.get_search_active_index() != 1 {
                        return Err("Search Down key did not advance the active result".into());
                    }
                    qa_search_key(ui, slint::platform::Key::UpArrow);
                    if ui.get_search_active_index() != 0 {
                        return Err("Search Up key did not restore the previous result".into());
                    }
                    record["keyboardDownUp"] = json!(true);
                    ui.set_search_query("52".into());
                    ui.invoke_search("52".into());
                    self.expected_search_id = state.borrow().search_id;
                    self.phase = 182;
                    self.since = Instant::now();
                }
                182 if !ui.get_search_busy()
                    && state.borrow().search_completed_id == Some(self.expected_search_id)
                    && self.since.elapsed() > Duration::from_millis(220) =>
                {
                    let locale = if ui.get_arabic() { "ar" } else { "en" };
                    qa_named_snapshot(ui, &self.output, &format!("search-number-{locale}"))?;
                    let s = state.borrow();
                    if !s.hits.iter().any(|hit| hit.badge == "52")
                        || !s
                            .hits
                            .iter()
                            .any(|hit| hit.page == 52 && hit.badge.is_empty())
                    {
                        return Err(
                            "Numeric search did not distinguish surah 52 from page 52".into()
                        );
                    }
                    let (surah_index, surah_page) = s
                        .hits
                        .iter()
                        .enumerate()
                        .find(|(_, hit)| hit.badge == "52")
                        .map(|(index, hit)| (index as i32, hit.page))
                        .ok_or("Numeric search lost surah 52")?;
                    drop(s);
                    self.chrome_records
                        .last_mut()
                        .ok_or("Missing chrome record")?["numericSearchDistinguishesSurahAndPage"] =
                        json!(true);
                    if ui.get_search_active_index() != -1 {
                        return Err("A changed search retained its previous active result".into());
                    }
                    for _ in 0..=surah_index {
                        qa_search_key(ui, slint::platform::Key::DownArrow);
                    }
                    if ui.get_search_active_index() != surah_index {
                        return Err(
                            "Keyboard selection did not reach the numeric surah result".into()
                        );
                    }
                    qa_search_key(ui, slint::platform::Key::Return);
                    if !ui.get_panel().is_empty()
                        || state.borrow().page != surah_page
                        || state.borrow().selection.is_some()
                    {
                        return Err(
                            "Search Enter did not choose the validated result and close the dialog"
                                .into(),
                        );
                    }
                    let record = self
                        .chrome_records
                        .last_mut()
                        .ok_or("Missing chrome record")?;
                    record["keyboardEnterChoosesResult"] = json!(true);
                    record["chosenSurahPage"] = json!(surah_page);
                    self.phase = 183;
                    self.since = Instant::now();
                }
                183 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(220) =>
                {
                    ui.set_panel("settings".into());
                    self.phase = 184;
                    self.since = Instant::now();
                }
                184 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(300) =>
                {
                    let locale = if ui.get_arabic() { "ar" } else { "en" };
                    qa_named_snapshot(ui, &self.output, &format!("settings-{locale}"))?;
                    // Recite (beta): its Options section once turned on, then
                    // the bar along the bottom and at the side. The page must
                    // keep its full size in both.
                    let canvas = (ui.get_canvas_w(), ui.get_canvas_h());
                    if ui.get_recite_available() {
                        ui.set_recite_enabled(true);
                        // Scroll Options down to the Recite section.
                        let x = if ui.get_arabic() {
                            ui.window().size().width as f32 / ui.window().scale_factor() - 200.
                        } else {
                            200.
                        };
                        ui.window()
                            .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
                                position: slint::LogicalPosition::new(x, 400.),
                                delta_x: 0.,
                                delta_y: -420.,
                            });
                        self.recite_canvas = canvas;
                        self.phase = 185;
                        self.since = Instant::now();
                    } else {
                        self.phase = 189;
                    }
                }
                185 if self.since.elapsed() > Duration::from_millis(250) => {
                    let locale = if ui.get_arabic() { "ar" } else { "en" };
                    qa_named_snapshot(ui, &self.output, &format!("settings-recite-{locale}"))?;
                    ui.set_panel("".into());
                    ui.set_recite_introduced(true);
                    // In the toolbar, or floating at the bottom when the
                    // window is too narrow for it.
                    ui.set_recite_bar(0);
                    ui.set_recite_open(true);
                    self.phase = 186;
                    self.since = Instant::now();
                }
                186 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(300) =>
                {
                    let locale = if ui.get_arabic() { "ar" } else { "en" };
                    if (ui.get_canvas_w(), ui.get_canvas_h()) != self.recite_canvas {
                        return Err("The Recite bar made the page smaller".into());
                    }
                    qa_named_snapshot(ui, &self.output, &format!("recite-toolbar-{locale}"))?;
                    ui.set_recite_bar(2);
                    self.phase = 188;
                    self.since = Instant::now();
                }
                188 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(300) =>
                {
                    let locale = if ui.get_arabic() { "ar" } else { "en" };
                    if (ui.get_canvas_w(), ui.get_canvas_h()) != self.recite_canvas {
                        return Err("The floating Recite bar made the page smaller".into());
                    }
                    qa_named_snapshot(ui, &self.output, &format!("recite-bottom-{locale}"))?;
                    ui.set_recite_bar(1);
                    self.phase = 187;
                    self.since = Instant::now();
                }
                187 if !ui.get_render_busy()
                    && self.since.elapsed() > Duration::from_millis(300) =>
                {
                    let locale = if ui.get_arabic() { "ar" } else { "en" };
                    if (ui.get_canvas_w(), ui.get_canvas_h()) != self.recite_canvas {
                        return Err("The Recite side strip made the page smaller".into());
                    }
                    qa_named_snapshot(ui, &self.output, &format!("recite-side-{locale}"))?;
                    ui.set_recite_open(false);
                    ui.set_recite_bar(0);
                    ui.set_recite_enabled(false);
                    self.phase = 189;
                    self.since = Instant::now();
                }
                189 => {
                    if !ui.get_arabic() {
                        ui.set_panel("".into());
                        ui.set_arabic(true);
                        self.phase = 180;
                        self.since = Instant::now();
                    } else {
                        if self.chrome_records.len() != 2 {
                            return Err(
                                "Chrome QA did not complete both interface languages".into()
                            );
                        }
                        json_file(
                            &self.output.join("chrome-search-qa.json"),
                            &json!({"passed":true,"locales":self.chrome_records,"windowWidth":ui.window().size().width as f32 / ui.window().scale_factor(),"scope":"Slint layout bounds, native search results and renderer snapshots; not screen-reader or physical mixed-monitor certification"}),
                        )?;
                        self.phase = 105;
                    }
                }
                _ => {}
            }
            if self.phase != 105 {
                return Ok(false);
            }
            self.done = true;
            json_file(
                &self.output.join("qa-report.json"),
                &json!({"passed":true,"cases":self.records,"scope":"Native source pixels, real hit/study/search, fixed settings overlay, separate study column and window checks; not displayed-FPS, Narrator or production-migration certification"}),
            )?;
            return Ok(true);
        }
        let pages = [1, 319, 337, 367, 531, 603, 2, 295];
        match self.phase {
            0 => {
                self.expected_selection = None;
                ui.set_panel("".into());
                ui.set_study_body("".into());
                ui.set_motion_enabled(self.index.is_multiple_of(2));
                ui.set_arabic(self.index >= 4);
                ui.set_theme(if self.index == 3 {
                    2
                } else {
                    (self.index % 2) as i32
                });
                ui.set_dark(matches!(ui.get_theme(), 0 | 3 | 4));
                ui.set_contextual(self.index % 3 == 1);
                ui.set_single_page(self.index == 7);
                ui.set_show_clock(false);
                let size = if self.index.is_multiple_of(3) {
                    (780., 540.)
                } else if self.index % 3 == 1 {
                    (1180., 820.)
                } else {
                    (1420., 900.)
                };
                ui.window()
                    .set_size(slint::LogicalSize::new(size.0, size.1));
                set_page(ui, state, queue, pages[self.index], None);
                self.phase = 1;
                self.since = Instant::now();
            }
            1 if !ui.get_render_busy()
                && ui.get_previous_book().size().width == 0
                && state.borrow().committed == state.borrow().generation
                && self.since.elapsed() > Duration::from_millis(350) =>
            {
                let s = state.borrow();
                let pixels = ui.window().take_snapshot()?;
                png(
                    &self
                        .output
                        .join(format!("case-{:02}-reader.png", self.index + 1)),
                    pixels.as_bytes(),
                    pixels.width(),
                    pixels.height(),
                )?;
                let (expected, w, h) = s
                    .qa_pixels
                    .as_ref()
                    .ok_or("Missing expected native pixels")?;
                let scale = ui.window().scale_factor();
                let x = ((ui.get_canvas_x() + ui.get_image_x()) * scale).round() as u32;
                let y = ((ui.get_canvas_y() + ui.get_image_y()) * scale).round() as u32;
                if x + w > pixels.width() || y + h > pixels.height() {
                    return Err("Native book extends outside window snapshot".into());
                }
                let mut differences = 0u64;
                for row in 0..*h {
                    for col in 0..*w {
                        let expected_index = ((row * w + col) * 4) as usize;
                        let actual_index = (((row + y) * pixels.width() + col + x) * 4) as usize;
                        // The anti-aliased frame edge blends with the window
                        // behind it; everything inside the frame is exact.
                        if expected[expected_index + 3] == 255
                            && expected[expected_index..expected_index + 4]
                                != pixels.as_bytes()[actual_index..actual_index + 4]
                        {
                            differences += 1;
                        }
                    }
                }
                png(
                    &self
                        .output
                        .join(format!("case-{:02}-native.png", self.index + 1)),
                    expected,
                    *w,
                    *h,
                )?;
                let mut record = s.last.clone();
                record["arabic"] = json!(ui.get_arabic());
                record["dark"] = json!(ui.get_dark());
                record["theme"] = json!(ui.get_theme());
                record["contextual"] = json!(ui.get_contextual());
                record["forceSinglePage"] = json!(ui.get_single_page());
                record["scale"] = json!(scale);
                record["compositorPixelDifferences"] = json!(differences);
                record["cropOrigin"] = json!([x, y]);
                self.records.push(record);
                if differences > 0 {
                    return Err(format!("Native-to-Slint pixel comparison differed at {differences} pixels in case {}",self.index+1).into());
                }
                self.unchanged = (s.committed, s.render_count, image_geometry(ui));
                drop(s);
                ui.set_panel("settings".into());
                self.phase = 2;
                self.since = Instant::now();
            }
            2 if self.since.elapsed() > Duration::from_millis(300) => {
                let s = state.borrow();
                if self.unchanged != (s.committed, s.render_count, image_geometry(ui)) {
                    return Err(
                        "Opening settings changed native book geometry or rerendered it".into(),
                    );
                }
                let pixels = ui.window().take_snapshot()?;
                png(
                    &self
                        .output
                        .join(format!("case-{:02}-settings.png", self.index + 1)),
                    pixels.as_bytes(),
                    pixels.width(),
                    pixels.height(),
                )?;
                drop(s);
                ui.set_panel("search".into());
                ui.set_search_query("2:255".into());
                ui.invoke_search("2:255".into());
                self.expected_search_id = state.borrow().search_id;
                self.phase = 3;
                self.since = Instant::now();
            }
            3 if state.borrow().search_completed_id == Some(self.expected_search_id)
                && self.since.elapsed() > Duration::from_millis(300) =>
            {
                let s = state.borrow();
                if !s.hits.iter().any(|hit| hit.key == Some((2, 255))) {
                    return Err("Real verse-reference search did not return 2:255".into());
                }
                self.records.last_mut().unwrap()["searchReferenceVerified"] = json!(true);
                let probe = s.probe.ok_or("No source-based hit probe")?;
                self.turns_before_study = s.book_turns;
                self.expected_selection = Some(probe.2);
                drop(s);
                ui.set_panel("".into());
                ui.invoke_pick_ayah(ui.get_image_x() + probe.0, ui.get_image_y() + probe.1);
                self.phase = 4;
                self.since = Instant::now();
            }
            4 if !ui.get_render_busy()
                && !ui.get_study_body().is_empty()
                && self.since.elapsed() > Duration::from_millis(350) =>
            {
                let s = state.borrow();
                if s.selection != self.expected_selection
                    || s.committed != s.generation
                    || s.committed == self.unchanged.0
                    || ui.get_panel() != "study"
                {
                    return Err("Source hit did not commit the expected study selection".into());
                }
                if s.book_turns != self.turns_before_study {
                    return Err("Opening tafsir started a book-fold transition".into());
                }
                let logical_width = ui.window().size().width as f32 / ui.window().scale_factor();
                let reserved = if ui.get_arabic() {
                    ui.get_canvas_x() + ui.get_image_x() + ui.get_image_w()
                        <= logical_width - (344_f32.min(logical_width * 0.4 - 20.)) - 16.
                } else {
                    ui.get_canvas_x() + ui.get_image_x()
                        >= 344_f32.min(logical_width * 0.4 - 20.) + 16.
                };
                if !reserved {
                    return Err("Study column did not reserve reading space".into());
                }
                drop(s);
                let pixels = ui.window().take_snapshot()?;
                if !(34.0..=38.0).contains(&ui.get_study_choice_height()) {
                    return Err(format!(
                        "Tafsir source field grew to {} DIP",
                        ui.get_study_choice_height()
                    )
                    .into());
                }
                png(
                    &self
                        .output
                        .join(format!("case-{:02}-study.png", self.index + 1)),
                    pixels.as_bytes(),
                    pixels.width(),
                    pixels.height(),
                )?;
                self.records.last_mut().unwrap()["originalHitAndBundledStudyVerified"] =
                    json!(true);
                self.records.last_mut().unwrap()["studyReservedColumn"] = json!(true);
                self.records.last_mut().unwrap()["studyHasNoBookFold"] = json!(true);
                self.records.last_mut().unwrap()["studyChoiceHeight"] =
                    json!(ui.get_study_choice_height());
                json_file(
                    &self.output.join(format!("case-{:02}.json", self.index + 1)),
                    self.records.last().unwrap(),
                )?;
                if self.index == 0 {
                    let s = state.borrow();
                    let probe = s.probe.ok_or("Missing study hover probe")?;
                    self.unchanged = (s.committed, s.render_count, image_geometry(ui));
                    drop(s);
                    qa_hover_pointer(ui, probe.0, probe.1);
                    self.phase = 5;
                } else {
                    self.index += 1;
                    self.phase = 0;
                }
                self.since = Instant::now();
            }
            5 if ui.get_hover_rects().row_count() > 0 => {
                let s = state.borrow();
                if self.unchanged != (s.committed, s.render_count, image_geometry(ui)) {
                    return Err("Study hover changed the native book geometry".into());
                }
                drop(s);
                ui.set_context_open(true);
                self.phase = 6;
                self.since = Instant::now();
            }
            6 if self.since.elapsed() > Duration::from_millis(100) => {
                let s = state.borrow();
                if ui.get_hover_rects().row_count() != 0
                    || self.unchanged != (s.committed, s.render_count, image_geometry(ui))
                {
                    return Err("Opening the context menu did not clear study hover".into());
                }
                let probe = s.probe.ok_or("Missing study hover probe")?;
                drop(s);
                ui.set_context_open(false);
                ui.invoke_hover_moved(ui.get_image_x() + probe.0, ui.get_image_y() + probe.1);
                // Cancel a pending throttled request before it can publish.
                ui.set_context_open(true);
                self.phase = 7;
                self.since = Instant::now();
            }
            7 if self.since.elapsed() > Duration::from_millis(120) => {
                let s = state.borrow();
                if ui.get_hover_rects().row_count() != 0
                    || self.unchanged != (s.committed, s.render_count, image_geometry(ui))
                {
                    return Err("A cancelled study hover was published".into());
                }
                drop(s);
                json_file(
                    &self.output.join("hover-study-qa.json"),
                    &json!({"passed":true,"nativeProbe":true,"contextClears":true,"pendingHoverCancelled":true,"nativeRerenders":0,"slintPointerRouting":true,"noButtonPressed":true}),
                )?;
                ui.set_context_open(false);
                self.index += 1;
                self.phase = 0;
                self.since = Instant::now();
            }
            _ => {}
        }
        Ok(false)
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    if let Some(index) = args.iter().position(|arg| arg == "--qa-audio") {
        let out = PathBuf::from(
            args.get(index + 1)
                .ok_or("Missing audio verification output")?,
        );
        let fixture = PathBuf::from(
            args.get(index + 2)
                .ok_or("Missing original audio fixture directory")?,
        );
        #[cfg(windows)]
        return audio_qa::run(&out, &fixture);
        #[cfg(not(windows))]
        return Err(format!(
            "Audio verification needs the Windows recitation engine ({} {})",
            out.display(),
            fixture.display()
        )
        .into());
    }
    if let Some(index) = args.iter().position(|arg| arg == "--qa-recitation") {
        let out = PathBuf::from(
            args.get(index + 1)
                .ok_or("Missing recitation verification output")?,
        );
        return recitation::qa::run(&out);
    }
    let qa_output = args
        .iter()
        .position(|a| a == "--qa-output")
        .map(|i| {
            args.get(i + 1)
                .map(PathBuf::from)
                .ok_or("Missing QA output")
        })
        .transpose()?;
    let player_output = args
        .iter()
        .position(|arg| arg == "--qa-player")
        .map(|i| {
            args.get(i + 1)
                .map(PathBuf::from)
                .ok_or("Missing main-player QA output")
        })
        .transpose()?;
    if qa_output.is_some() && player_output.is_some() {
        return Err("Choose one QA mode".into());
    }
    let player_profile = if let Some(out) = &player_output {
        let i = args.iter().position(|arg| arg == "--qa-player").unwrap();
        let fixture = PathBuf::from(args.get(i + 2).ok_or("Missing original audio fixture")?);
        fs::create_dir(out)?;
        let fixture_out = out.join("verified-fixture");
        #[cfg(windows)]
        let proof = audio_qa::seed(&fixture_out, &fixture)?;
        #[cfg(not(windows))]
        let proof: Vec<Value> = {
            let _ = (&fixture_out, &fixture);
            Err("Player verification needs the Windows recitation engine")?
        };
        json_file(
            &out.join("audio-fixture.json"),
            &json!({"files":proof,"source":fixture,"copiedProfile":fixture_out.join("profile")}),
        )?;
        Some(fixture_out.join("profile"))
    } else {
        None
    };
    if let Some(output) = &qa_output {
        fs::create_dir(output)?;
    }
    let profile_directory = if let Some(profile) = player_profile {
        profile
    } else if let Some(index) = args.iter().position(|arg| arg == "--profile") {
        PathBuf::from(
            args.get(index + 1)
                .ok_or("Missing isolated profile directory")?,
        )
    } else if let Some(out) = &qa_output {
        out.join("profile")
    } else {
        preferences::default_profile_directory()?
    };
    // Software rendering held a maximized fold under 60 Hz on the test PC, and
    // the GPU kept settled native pixels identical. "skia" falls back to
    // software by itself when no GPU surface can start, and this override
    // remains, as a launch option only, for drivers that start but misbehave.
    let software_rendering = match args
        .iter()
        .position(|arg| arg == "--renderer")
        .map(|i| args.get(i + 1).and_then(|value| value.to_str()))
    {
        Some(Some("software")) => true,
        Some(Some("gpu")) => false,
        Some(_) => return Err("--renderer must be gpu or software".into()),
        // A choice saved by an earlier version stays until it is turned off.
        None => preferences::saved_software_rendering(&profile_directory),
    };
    // For comparing turn speeds without a rebuild, e.g. `--turn-ms 285`.
    if let Some(i) = args.iter().position(|arg| arg == "--turn-ms") {
        match args
            .get(i + 1)
            .and_then(|value| value.to_str())
            .and_then(|value| value.parse::<i64>().ok())
        {
            Some(ms) => turn_queue::set_turn_ms(ms),
            None => return Err("--turn-ms needs a number of milliseconds".into()),
        }
    }
    let backend = slint::BackendSelector::new();
    // Linux desktops match a window to its launcher entry (and icon) by this
    // name, the same as the .desktop file's.
    #[cfg(all(unix, not(target_os = "macos")))]
    let backend = backend.with_winit_window_attributes_hook(|attributes| {
        let attributes = winit::platform::wayland::WindowAttributesExtWayland::with_name(
            attributes,
            LINUX_APP_ID,
            "",
        );
        winit::platform::x11::WindowAttributesExtX11::with_name(
            attributes,
            LINUX_APP_ID,
            LINUX_APP_ID,
        )
    });
    // A normal macOS window: the traffic-light buttons sit over the app's own
    // header, which fills the window up to the top edge.
    #[cfg(target_os = "macos")]
    let backend = backend.with_winit_window_attributes_hook(|attributes| {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attributes
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
    });
    backend
        .backend_name("winit".into())
        .renderer_name(
            if software_rendering {
                "skia-software"
            } else {
                "skia"
            }
            .into(),
        )
        .select()?;
    startup_mark("backend selected");
    let ui = ReaderWindow::new()?;
    ui.set_native_titlebar(cfg!(target_os = "macos"));
    startup_mark("window created");
    ui.on_compute_fold(|progress, width, height, single, direction, top| {
        let scene = page_animation::fold_scene(width, height, single, direction, progress, top);
        FoldGeometry {
            plane_x: scene.plane[0],
            plane_y: scene.plane[1],
            plane_angle: scene.plane[2],
            back_x: scene.back[0],
            back_y: scene.back[1],
            back_angle: scene.back[2],
        }
    });
    let resource_directory = resource_root()?;
    #[cfg(recite)]
    let recite_profile = profile_directory.clone();
    let controller = Rc::new(controls::Controller::open(
        &ui,
        &resource_directory,
        profile_directory,
        qa_output.is_some() || player_output.is_some(),
    )?);
    startup_mark("settings and controls ready");
    ui.set_pointer_hover_enabled(qa_output.is_none());
    let (worker, rx) = start_worker(
        resource_directory,
        ui.as_weak(),
        controller.tafsir_library(),
    );
    let state = Rc::new(RefCell::new(State {
        prefetched_pages: Vec::new(),
        prefetch_bytes: 0,
        prime_scheduled: None,
        settle_scheduled: None,
        #[cfg(target_os = "macos")]
        pace_first_turn: !software_rendering,
        drag_finish: None,
        book_turns: 0,
        page: 1,
        qa: qa_output.is_some(),
        ..State::default()
    }));
    controller.initialize_state(&ui, &state);
    let queue = worker.queue.clone();
    #[cfg(recite)]
    let _recite = recite::Recite::open(&ui, &state, &queue, &recite_profile);
    ui.set_recite_available(cfg!(recite));
    {
        let weak = ui.as_weak();
        ui.on_window_action(move |action| {
            if let Some(ui) = weak.upgrade() {
                if action == 2 {
                    let _ = slint::quit_event_loop();
                    return;
                }
                ui.window().with_winit_window(|window| match action {
                    0 => window.set_minimized(true),
                    1 => {
                        window.set_maximized(!window.is_maximized());
                        ui.set_window_maximized(window.is_maximized());
                    }
                    3 => {
                        let _ = window.drag_window();
                    }
                    _ => {}
                });
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_resize_edge(move |edge| {
            if let Some(ui) = weak.upgrade() {
                let direction = match edge {
                    0 => winit::window::ResizeDirection::West,
                    1 => winit::window::ResizeDirection::East,
                    2 => winit::window::ResizeDirection::North,
                    3 => winit::window::ResizeDirection::South,
                    4 => winit::window::ResizeDirection::NorthWest,
                    5 => winit::window::ResizeDirection::NorthEast,
                    6 => winit::window::ResizeDirection::SouthWest,
                    _ => winit::window::ResizeDirection::SouthEast,
                };
                ui.window().with_winit_window(|window| {
                    let _ = window.drag_resize_window(direction);
                });
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let queue = queue.clone();
        let modifiers = std::cell::Cell::new(winit::keyboard::ModifiersState::empty());
        let swipe = RefCell::new(swipe::Swipe::default());
        #[cfg(target_os = "macos")]
        let fullscreen_timer = slint::Timer::default();
        ui.window().on_winit_window_event(move |window, event| {
            if let Some(ui) = weak.upgrade() {
                dismiss_hint(&ui, event, f64::from(window.scale_factor()));
                if let winit::event::WindowEvent::MouseWheel { delta, phase, .. } = event {
                    swipe_scrolled(
                        &ui,
                        &mut swipe.borrow_mut(),
                        *delta,
                        *phase,
                        f64::from(window.scale_factor()),
                    );
                }
                if matches!(event, winit::event::WindowEvent::Focused(false)) {
                    let action = swipe.borrow_mut().cancel();
                    apply_swipe(&ui, &mut swipe.borrow_mut(), action);
                }
                // The green button changes full screen without asking the app.
                #[cfg(target_os = "macos")]
                if matches!(event, winit::event::WindowEvent::Resized(_)) {
                    if !ui.get_fullscreen() {
                        follow_native_fullscreen(&ui);
                    }
                    // Leaving is only reported once its animation has ended.
                    let weak = weak.clone();
                    fullscreen_timer.start(
                        slint::TimerMode::SingleShot,
                        Duration::from_millis(900),
                        move || {
                            if let Some(ui) = weak.upgrade() {
                                follow_native_fullscreen(&ui);
                            }
                        },
                    );
                }
            }
            match event {
                winit::event::WindowEvent::RedrawRequested => {
                    REDRAW_EVENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                winit::event::WindowEvent::Occluded(_) | winit::event::WindowEvent::Focused(_)
                    if portable_render::timing_enabled() =>
                {
                    eprintln!(
                        "[timing] window {event:?} after {} redraws",
                        REDRAW_EVENTS.load(std::sync::atomic::Ordering::Relaxed)
                    );
                }
                _ => {}
            }
            if let Some(ui) = weak.upgrade() {
                if matches!(event, winit::event::WindowEvent::KeyboardInput { .. }) {
                    ui.set_keyboard_focus(true);
                }
                if matches!(
                    event,
                    winit::event::WindowEvent::MouseInput {
                        state: winit::event::ElementState::Pressed,
                        ..
                    }
                ) {
                    ui.set_keyboard_focus(false);
                }
            }
            if let winit::event::WindowEvent::ModifiersChanged(value) = event {
                modifiers.set(value.state());
            }
            if let winit::event::WindowEvent::Focused(false) = event {
                modifiers.set(winit::keyboard::ModifiersState::empty());
                // Windows may never deliver the key-up for a key held across focus loss.
                state.borrow_mut().turns.release_repeats();
            }
            if let winit::event::WindowEvent::KeyboardInput { event: key, .. } = event
                && key.state == winit::event::ElementState::Pressed
                && !key.repeat
                && let Some(ui) = weak.upgrade()
            {
                use winit::keyboard::{KeyCode, PhysicalKey};
                let PhysicalKey::Code(code) = key.physical_key else {
                    return EventResult::Propagate;
                };
                let combo = shortcuts::combo(modifiers.get(), code);
                // Recording a new shortcut in Options takes the next key press.
                let capturing = ui.get_shortcut_capture();
                if capturing >= 0 {
                    match code {
                        KeyCode::Escape => ui.set_shortcut_capture(-1),
                        KeyCode::Backspace | KeyCode::Delete => {
                            ui.invoke_shortcut_captured(capturing, "".into())
                        }
                        _ => match combo {
                            Some(combo) => ui.invoke_shortcut_captured(capturing, combo.into()),
                            // A modifier on its own: keep waiting for the key.
                            None if matches!(
                                code,
                                KeyCode::ControlLeft
                                    | KeyCode::ControlRight
                                    | KeyCode::ShiftLeft
                                    | KeyCode::ShiftRight
                                    | KeyCode::AltLeft
                                    | KeyCode::AltRight
                            ) => {}
                            None => ui.set_shortcut_status(
                                if ui.get_arabic() {
                                    "استخدم Ctrl أو Alt مع مفتاح، أو أحد مفاتيح F."
                                } else {
                                    "Use Ctrl or Alt with a key, or a function key."
                                }
                                .into(),
                            ),
                        },
                    }
                    return EventResult::PreventDefault;
                }
                let action = combo
                    .and_then(|combo| state.borrow().shortcuts.iter().position(|s| *s == combo));
                match action {
                    Some(0) => ui.invoke_open_search(),
                    Some(1) => ui.set_panel("listen".into()),
                    Some(2) => ui.set_panel("settings".into()),
                    Some(3) => ui.set_panel("downloads".into()),
                    Some(4) => ui.set_panel("bookmarks".into()),
                    Some(5) if ui.get_audio_active() => ui.invoke_audio_toggle(),
                    Some(6) => ui.invoke_fullscreen_requested(),
                    _ => return EventResult::Propagate,
                }
                return EventResult::PreventDefault;
            }
            if matches!(
                event,
                winit::event::WindowEvent::Focused(true)
                    | winit::event::WindowEvent::Occluded(false)
            ) {
                let invalidate = matches!(event, winit::event::WindowEvent::Occluded(false));
                let weak = weak.clone();
                let state = state.clone();
                let queue = queue.clone();
                slint::Timer::single_shot(Duration::from_millis(20), move || {
                    if let Some(ui) = weak.upgrade() {
                        // A fresh render replaces the generation, which would
                        // cancel a turn in progress and the keys queued behind
                        // it. macOS reports uncovering often (Mission Control,
                        // a window passing over); the redraw below suffices.
                        let turning = ui.get_turn_running() || !state.borrow().turns.is_empty();
                        if invalidate && !turning {
                            state.borrow_mut().requested = None;
                            request_render(&ui, &state, &queue);
                        }
                        ui.window()
                            .with_winit_window(|window| window.request_redraw());
                    }
                });
            }
            if let Some(ui) = weak.upgrade() {
                if matches!(event, winit::event::WindowEvent::RedrawRequested)
                    && ui.get_turn_running()
                {
                    let now = Instant::now();
                    let mut s = state.borrow_mut();
                    // On macOS sample_turn_progress keeps these instead.
                    let record = !cfg!(target_os = "macos");
                    if record {
                        s.motion_progress = ui.get_turn_progress();
                    }
                    if record && s.turn_progress_samples.len() < 240 {
                        let progress = s.motion_progress;
                        s.turn_progress_samples.push(progress);
                    }
                    if record
                        && let Some(previous) = s.turn_last_redraw.replace(now)
                        && s.turn_redraw_intervals.len() < 240
                    {
                        s.turn_redraw_intervals
                            .push(now.duration_since(previous).as_secs_f64() * 1000.);
                    }
                    let generation = s.generation;
                    let prime = ui.get_turn_priming() && s.prime_scheduled != Some(generation);
                    if prime {
                        s.prime_scheduled = Some(generation);
                    }
                    // Read once, by the frame that starts the turn.
                    let turn_ms = prime.then(|| turn_queue::next_turn_ms(!s.turns.is_empty()));
                    let keep_release_ms = s.drag_finish.is_some();
                    drop(s);
                    if let Some(turn_ms) = turn_ms {
                        if !keep_release_ms {
                            ui.set_turn_duration(turn_ms);
                        }
                        let weak = weak.clone();
                        let state = state.clone();
                        let queue = queue.clone();
                        // This event propagates to Slint's first paint with
                        // both textures installed and progress held at zero.
                        // Start motion on the following event-loop turn.
                        slint::Timer::single_shot(Duration::ZERO, move || {
                            if let Some(ui) = weak.upgrade() {
                                release_primed_turn(&ui, &state, &queue, generation);
                            }
                        });
                    }
                }
                ui.window()
                    .with_winit_window(|window| ui.set_window_maximized(window.is_maximized()));
            }
            EventResult::Propagate
        });
    }
    let render_timer = Rc::new(slint::Timer::default());
    let search_timer = Rc::new(slint::Timer::default());
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        let timer = render_timer.clone();
        ui.on_render_requested(move |_, _| {
            let weak = weak.clone();
            let state = state.clone();
            let queue = queue.clone();
            timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(65),
                move || {
                    if let Some(ui) = weak.upgrade() {
                        request_render(&ui, &state, &queue);
                    }
                },
            );
        });
    }
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        ui.on_worker_ready(move || {
            if let Some(ui) = weak.upgrade() {
                // Each successful send schedules its own callback. Process
                // one result per turn so a fast stream of fold frames cannot
                // monopolize the UI event loop and starve painting or input.
                if let Ok(output) = rx.try_recv() {
                    queue.wake.notify_one();
                    apply_output(&ui, &state, &queue, output);
                }
            }
        });
    }
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        ui.on_navigate(move |delta| {
            if let Some(ui) = weak.upgrade() {
                // A running turn is never cancelled or restarted. Later requests
                // wait for it, and a drag owns the page until it is released.
                let swipe_speed = ui.get_drag_release_speed();
                if ui.get_render_busy() {
                    if !ui.get_drag_active() {
                        let asked = if swipe_speed >= 0. {
                            turn_queue::Asked::Swipe
                        } else {
                            turn_queue::Asked::Press
                        };
                        state.borrow_mut().turns.push(delta.clamp(-1, 1), asked);
                        // Racing does not wait for the turn it overtakes.
                        if turn_queue::racing() && ui.get_turn_running() && !ui.get_drag_canceling()
                        {
                            // Afterwards: the waiting turn is made through this
                            // callback, which Slint does not run inside itself.
                            let generation = state.borrow().generation;
                            let weak = weak.clone();
                            let state = state.clone();
                            let queue = queue.clone();
                            slint::Timer::single_shot(Duration::ZERO, move || {
                                if let Some(ui) = weak.upgrade() {
                                    finish_turn(&ui, &state, &queue, generation, true, 0);
                                }
                            });
                        }
                    }
                    return;
                }
                if swipe_speed >= 0. {
                    turn_queue::set_next_ms(turn_queue::swipe_ms(0., swipe_speed.into()));
                }
                if !ui.get_drag_active() {
                    ui.set_turn_top(false);
                    state.borrow_mut().drag_finish = None;
                }
                let page = state.borrow().page;
                let geometry = app_core::book_geometry(app_core::Rect {
                    x: 0.,
                    y: 4.,
                    w: if ui.get_single_page() {
                        ui.get_canvas_w().min(649.)
                    } else {
                        ui.get_canvas_w()
                    },
                    h: ui.get_canvas_h() - 8.,
                });
                // More than one step: swipes that waited for the last turn.
                let mut target = page;
                for _ in 0..delta.unsigned_abs().min(turn_queue::MAX_QUEUED as u32) {
                    target = app_core::destination(target, delta.signum(), geometry.single);
                }
                if target == page {
                    turn_queue::set_next_ms(0);
                    state.borrow_mut().turns.clear();
                }
                set_page_with_intent(&ui, &state, &queue, target, None, true);
            }
        });
    }
    {
        let state = state.clone();
        let weak = ui.as_weak();
        ui.on_navigate_key(move |delta, repeated| {
            if let Some(ui) = weak.upgrade() {
                turn_queue::set_racing(false);
                if !ui.get_render_busy() {
                    ui.invoke_navigate(delta);
                } else if !ui.get_drag_active() {
                    let asked = if repeated {
                        turn_queue::Asked::Repeat
                    } else {
                        turn_queue::Asked::Press
                    };
                    state.borrow_mut().turns.push(delta, asked);
                }
            }
        });
    }
    {
        let state = state.clone();
        ui.on_navigate_key_released(move || state.borrow_mut().turns.release_repeats());
    }
    {
        let origin = Rc::new(std::cell::Cell::new(1u32));
        let weak = ui.as_weak();
        let state_begin = state.clone();
        let origin_begin = origin.clone();
        ui.on_begin_page_drag(move |direction| {
            if let Some(ui) = weak.upgrade()
                && !ui.get_render_busy()
            {
                let page = state_begin.borrow().page;
                let single = state_begin.borrow().last["singlePage"]
                    .as_bool()
                    .unwrap_or(false);
                if app_core::destination(page, direction, single) == page {
                    return;
                }
                origin_begin.set(page);
                state_begin.borrow_mut().drag_finish = None;
                ui.set_turn_single(single);
                ui.set_drag_progress(0.);
                ui.set_drag_canceling(false);
                ui.set_drag_active(true);
                ui.invoke_hover_left();
                ui.invoke_navigate(direction);
            }
        });
        let weak = ui.as_weak();
        let state = state.clone();
        let queue = queue.clone();
        ui.on_end_page_drag(move |commit| {
            if let Some(ui) = weak.upgrade()
                && ui.get_drag_active()
            {
                let _ = ui.get_turn_progress();
                let loaded = ui.get_turn_running();
                let speed = ui.get_drag_release_speed();
                ui.set_turn_duration(if speed >= 0. {
                    turn_queue::swipe_ms(ui.get_drag_progress(), speed.into())
                } else {
                    turn_queue::release_ms(ui.get_drag_progress())
                });
                ui.set_drag_canceling(!commit && loaded);
                ui.set_drag_active(false);
                if commit && !loaded {
                    state.borrow_mut().drag_finish = Some((true, origin.get()));
                    return;
                }
                if !commit && !loaded {
                    set_page(&ui, &state, &queue, origin.get(), None);
                    return;
                }
                state.borrow_mut().drag_finish = Some((commit, origin.get()));
                settle_turn(&ui, &state, &queue);
            }
        });
    }
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        {
            let state = state.clone();
            let queue = queue.clone();
            let weak = weak.clone();
            ui.on_error_retry_requested(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_error_text("".into());
                    ui.set_error_retry(false);
                    state.borrow_mut().requested = None;
                    request_render(&ui, &state, &queue);
                }
            });
        }
        {
            let weak = weak.clone();
            ui.on_study_restyle(move || {
                if let Some(ui) = weak.upgrade() {
                    restyle_study(&ui);
                }
            });
        }
        {
            // Section pickers and page ends are read once, early.
            queue.push(Task::Sections);
            let queue = queue.clone();
            ui.on_sections_needed(move || queue.push(Task::Sections));
        }
        {
            let state = state.clone();
            let queue = queue.clone();
            let weak = weak.clone();
            ui.on_go_section(move |kind, index| {
                if let Some(ui) = weak.upgrade() {
                    let page = usize::try_from(kind)
                        .ok()
                        .zip(usize::try_from(index).ok())
                        .and_then(|(k, i)| state.borrow().section_pages.get(k)?.get(i).copied());
                    if let Some((_, page)) = page {
                        set_page(&ui, &state, &queue, page, None);
                    }
                }
            });
        }
        {
            let state = state.clone();
            let queue = queue.clone();
            let weak = weak.clone();
            ui.on_jump_page(move |value| {
                let Some(ui) = weak.upgrade() else {
                    return false;
                };
                match page_number(&value) {
                    Some(page) => {
                        set_page(&ui, &state, &queue, page, None);
                        true
                    }
                    None => false,
                }
            });
        }
        ui.on_go_page(move |value| {
            if let Some(ui) = weak.upgrade() {
                if let Some(page) = page_number(&value) {
                    set_page(&ui, &state, &queue, page, None);
                } else {
                    ui.set_render_status(
                        if ui.get_arabic() {
                            "أدخل رقم صفحة من 1 إلى 604"
                        } else {
                            "Enter a page from 1 to 604"
                        }
                        .into(),
                    );
                }
            }
        });
    }
    {
        let state = state.clone();
        let weak = ui.as_weak();
        ui.on_show_more_results(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_search_busy() {
                return;
            }
            let s = state.borrow();
            let model = ui.get_results();
            let Some(rows) = model.as_any().downcast_ref::<VecModel<SearchEntry>>() else {
                return;
            };
            let shown = rows.row_count();
            let more = (shown + RESULT_PAGE).min(s.hits.len());
            for hit in s.hits.get(shown..more).unwrap_or_default() {
                rows.push(search_entry(hit));
            }
        });
    }
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        let timer = search_timer.clone();
        ui.on_search(move |query| {
            let mut s = state.borrow_mut();
            s.search_id = s.search_id.wrapping_add(1).max(1);
            s.search_completed_id = None;
            s.hits.clear();
            let id = s.search_id;
            drop(s);
            if let Some(ui) = weak.upgrade() {
                ui.set_search_busy(true);
                ui.set_result_total(0);
                ui.set_search_status(
                    if ui.get_arabic() {
                        "جارٍ البحث…"
                    } else {
                        "Searching…"
                    }
                    .into(),
                );
            }
            timer.stop();
            if query.len() > 1024 || query.chars().count() > 256 {
                if let Some(ui) = weak.upgrade() {
                    ui.set_search_busy(false);
                    ui.set_results(ModelRc::new(VecModel::from(Vec::<SearchEntry>::new())));
                    ui.set_search_status(
                        if ui.get_arabic() {
                            "يرجى تقصير عبارة البحث."
                        } else {
                            "Please shorten the search text."
                        }
                        .into(),
                    );
                }
                return;
            }
            let queue = queue.clone();

            let weak = weak.clone();
            let query = query.to_string();
            timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(130),
                move || {
                    if let Some(ui) = weak.upgrade() {
                        queue.push(Task::Search(
                            id,
                            query.clone(),
                            ui.get_arabic(),
                            ui.get_search_mode(),
                        ));
                    }
                },
            );
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_search_mode_changed(move |mode| {
            if let Some(ui) = weak.upgrade() {
                ui.set_search_mode(mode.clamp(0, 5));
                ui.invoke_search(ui.get_search_query());
            }
        });
    }
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        let highlight_timer = Rc::new(slint::Timer::default());
        ui.on_choose_result(move |index| {
            if let Some(ui) = weak.upgrade() {
                if ui.get_search_busy() {
                    return false;
                }
                let hit = usize::try_from(index)
                    .ok()
                    .and_then(|i| state.borrow().hits.get(i).cloned());
                if let Some(hit) = hit {
                    state.borrow_mut().quiet_selection = hit.key;
                    set_page(&ui, &state, &queue, hit.page, hit.key);
                    if let Some(key) = hit.key {
                        // Show where the ayah is for ten seconds, then clear
                        // the highlight unless the reader has moved on or
                        // opened its tafsir.
                        let weak = weak.clone();
                        let state = state.clone();
                        let queue = queue.clone();
                        highlight_timer.start(
                            slint::TimerMode::SingleShot,
                            Duration::from_secs(10),
                            move || {
                                if let Some(ui) = weak.upgrade() {
                                    let clear = {
                                        let s = state.borrow();
                                        s.quiet_selection == Some(key) && s.selection == Some(key)
                                    };
                                    if clear && ui.get_panel() != "study" {
                                        {
                                            let mut s = state.borrow_mut();
                                            s.quiet_selection = None;
                                            s.selection = None;
                                            s.selection_page = 0;
                                        }
                                        request_render(&ui, &state, &queue);
                                    }
                                }
                            },
                        );
                    }
                    return true;
                }
            }
            false
        });
    }
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        ui.on_pick_ayah(move |x, y| {
            if let Some(ui) = weak.upgrade()
                && !ui.get_render_busy()
            {
                queue.push(Task::Pick(
                    state.borrow().committed,
                    x - ui.get_image_x(),
                    y - ui.get_image_y(),
                    PickKind::Study,
                ));
            }
        });
    }
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        ui.on_pick_word(move |x, y| {
            if let Some(ui) = weak.upgrade()
                && !ui.get_render_busy()
            {
                queue.push(Task::Pick(
                    state.borrow().committed,
                    x - ui.get_image_x(),
                    y - ui.get_image_y(),
                    PickKind::Word {
                        x,
                        y,
                        study: ui.get_open_tafsir_on_click(),
                    },
                ));
            }
        });
    }
    let hover_timer = Rc::new(slint::Timer::default());
    let hover_pending: Rc<Cell<Option<(i32, f32, f32)>>> = Rc::new(Cell::new(None));
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        let timer = hover_timer.clone();
        let pending = hover_pending.clone();
        ui.on_hover_moved(move |x, y| {
            if let Some(ui) = weak.upgrade() {
                if ui.get_render_busy() || ui.get_context_open() {
                    return;
                }
                let s = state.borrow();
                if !hover_view_matches(&ui, &s) {
                    return;
                }
                pending.set(Some((
                    s.committed,
                    x - ui.get_image_x(),
                    y - ui.get_image_y(),
                )));
                drop(s);
                if timer.running() {
                    return;
                }
                let weak = weak.clone();
                let state = state.clone();
                let queue = queue.clone();
                let pending = pending.clone();
                timer.start(
                    slint::TimerMode::SingleShot,
                    Duration::from_millis(16),
                    move || {
                        let Some((generation, x, y)) = pending.take() else {
                            return;
                        };
                        let Some(ui) = weak.upgrade() else {
                            return;
                        };
                        if ui.get_render_busy() || ui.get_context_open() {
                            return;
                        }
                        let mut s = state.borrow_mut();
                        if generation != s.committed || !hover_view_matches(&ui, &s) {
                            return;
                        }
                        s.hover_sequence = s.hover_sequence.wrapping_add(1);
                        queue.push(Task::Hover(generation, s.hover_sequence, x, y));
                    },
                );
            }
        });
    }
    {
        let state = state.clone();
        let weak = ui.as_weak();
        let timer = hover_timer.clone();
        let pending = hover_pending.clone();
        ui.on_hover_left(move || {
            timer.stop();
            pending.set(None);
            if let Some(ui) = weak.upgrade() {
                let mut s = state.borrow_mut();
                s.hover_sequence = s.hover_sequence.wrapping_add(1);
                if ui.get_hover_rects().row_count() != 0 {
                    ui.set_hover_rects(ModelRc::new(VecModel::from(Vec::<HoverRect>::new())));
                }
            }
        });
    }
    controller.connect(&ui, &state, &queue);
    {
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        ui.on_close_study(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_study_closing(true);
                let weak = ui.as_weak();
                let state = state.clone();
                let queue = queue.clone();
                slint::Timer::single_shot(
                    Duration::from_millis(if ui.get_motion_enabled() { 170 } else { 0 }),
                    move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_study_closing(false);
                            let mut cleared = false;
                            if ui.get_panel() != "study" {
                                cleared = state.borrow_mut().selection.take().is_some();
                                ui.set_study_body("".into());
                            }
                            // A gliding book requests its own render when it lands,
                            // but only when its raster is the wrong size: one that
                            // already fits lands without a redraw. A cleared
                            // highlight is redrawn now; the glide maps a raster
                            // arriving mid-way onto the moving book, so the
                            // highlight no longer outlives the panel by seconds.
                            if !ui.get_book_sliding() || cleared {
                                request_render(&ui, &state, &queue);
                            }
                        }
                    },
                );
                ui.invoke_focus_reading();
            }
        });
    }
    {
        ui.window().on_close_requested(move || {
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        });
    }
    let failure = Rc::new(RefCell::new(None::<String>));
    let qa = qa_output.as_ref().map(|output| {
        Rc::new(RefCell::new(Qa {
            turns_before_study: 0,
            output: output.clone(),
            began: Instant::now(),
            index: 0,
            phase: 0,
            since: Instant::now(),
            records: Vec::new(),
            chrome_records: Vec::new(),
            recite_canvas: (0., 0.),
            unchanged: (0, 0, [0.; 8]),
            expected_selection: None,
            expected_search_id: 0,
            before_drag: None,
            software_rendering,
            maximized_frames: Vec::new(),
            maximized_turns: 0,
            maximized_start_page: 1,
            fast_start_progress: 0.,
            swipe: swipe::Swipe::default(),
            shaded_turns: 0,
            done: false,
        }))
    });
    let qa_timer = slint::Timer::default();
    if let Some(qa) = &qa {
        let qa = qa.clone();
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        let failure = failure.clone();
        qa_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(150),
            move || {
                if let Some(ui) = weak.upgrade() {
                    match qa.borrow_mut().step(&ui, &state, &queue) {
                        Ok(false) => {}
                        Ok(true) => {
                            let _ = slint::quit_event_loop();
                        }
                        Err(error) => {
                            *failure.borrow_mut() = Some(error.to_string());
                            let _ = slint::quit_event_loop();
                        }
                    }
                }
            },
        );
    }
    let player_qa = player_output
        .as_ref()
        .map(|out| Rc::new(RefCell::new(player_qa::PlayerQa::new(out.clone()))));
    if let Some(qa) = &player_qa {
        let qa = qa.clone();
        let state = state.clone();
        let queue = queue.clone();
        let weak = ui.as_weak();
        let failure = failure.clone();
        let controller = controller.clone();
        qa_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(80),
            move || {
                if let Some(ui) = weak.upgrade() {
                    match qa.borrow_mut().step(&ui, &state, &queue, &controller) {
                        Ok(false) => {}
                        Ok(true) => {
                            let _ = slint::quit_event_loop();
                        }
                        Err(error) => {
                            *failure.borrow_mut() = Some(error.to_string());
                            let _ = slint::quit_event_loop();
                        }
                    }
                }
            },
        );
    }
    // Starting the GPU takes most of a second on first show, and the page's
    // size is only known after it. Meanwhile the worker loads, shapes and lays
    // out the first spread, which does not depend on the window.
    queue.push(Task::Warm(state.borrow().page.max(1), ui.get_contextual()));
    startup_mark("showing window");
    ui.show()?;
    startup_mark("window shown");
    if std::env::var_os("QR_SWIPE_TEST").is_some() {
        swipe_test(&ui);
    }
    ui.window().with_winit_window(|window| {
        if let Some(icon) = window_icon() {
            window.set_window_icon(Some(icon));
        }
    });

    // The first render waits until the native window has its actual logical
    // dimensions and monitor scale. No pre-show physical resize is applied.
    {
        let weak = ui.as_weak();
        let state = state.clone();
        let queue = queue.clone();
        render_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(65),
            move || {
                if let Some(ui) = weak.upgrade() {
                    request_render(&ui, &state, &queue);
                    if ui.get_onboarding_complete() {
                        ui.invoke_focus_reading();
                    }
                }
            },
        );
    }
    let probe = match args
        .iter()
        .position(|arg| arg == "--first-run-probe")
        .map(|i| args.get(i + 1).and_then(|value| value.to_str()))
    {
        None => None,
        Some(Some("fresh")) => Some(first_run_probe::start(&ui, false)),
        Some(Some("relaunch")) => Some(first_run_probe::start(&ui, true)),
        Some(_) => return Err("--first-run-probe must be fresh or relaunch".into()),
    };
    slint::run_event_loop()?;
    qa_timer.stop();
    controller.finish(&ui, &state);
    render_timer.stop();
    search_timer.stop();
    queue.stop();
    let _ = ui.hide();
    if let Some(error) = probe.and_then(|probe| probe.failure()) {
        return Err(error.into());
    }
    if let Some(qa) = &qa {
        if !qa.borrow().done && failure.borrow().is_none() {
            *failure.borrow_mut() = Some("QA closed before completion".into());
        }
        if let Some(error) = failure.borrow().as_ref() {
            json_file(
                &qa.borrow().output.join("qa-failure.json"),
                &json!({"error":error,"records":qa.borrow().records}),
            )?;
        }
    }
    if let Some(qa) = &player_qa {
        if !qa.borrow().done && failure.borrow().is_none() {
            *failure.borrow_mut() = Some("Main player QA closed before completion".into());
        }
        if let Some(error) = failure.borrow().as_ref() {
            json_file(
                &qa.borrow()
                    .output_directory()
                    .join("player-qa-failure.json"),
                &json!({"error":error}),
            )?;
        }
    }
    // Dropping UI drops the output receiver callback before joining its worker.
    drop(ui);
    drop(state);
    drop(worker);
    if let Some(error) = failure.borrow().as_ref() {
        return Err(error.clone().into());
    }
    Ok(())
}
/// The window and taskbar icon: the .exe's own icon resource on Windows, the
/// app's PNG elsewhere (macOS takes the Dock icon from the app bundle instead).
#[cfg(windows)]
fn window_icon() -> Option<winit::window::Icon> {
    use winit::platform::windows::IconExtWindows;
    winit::window::Icon::from_resource(1, None).ok()
}
#[cfg(not(windows))]
fn window_icon() -> Option<winit::window::Icon> {
    let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!("../assets/app.png")));
    let mut reader = decoder.read_info().ok()?;
    let mut rgba = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut rgba).ok()?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return None;
    }
    rgba.truncate(frame.buffer_size());
    winit::window::Icon::from_rgba(rgba, frame.width, frame.height).ok()
}
/// The Linux desktop entry and window name: quran-mushaf-reader.desktop.
#[cfg(all(unix, not(target_os = "macos")))]
const LINUX_APP_ID: &str = "quran-mushaf-reader";

/// A startup failure: release builds have no console, so show it in a dialog
/// and keep the latest one in a small log beside the profile.
fn startup_failed(error: &str) -> ! {
    eprintln!("Reading prototype failed: {error}");
    let text: String = error.chars().take(4000).collect();
    if let Ok(directory) = preferences::default_profile_directory()
        && std::fs::create_dir_all(&directory).is_ok()
    {
        let _ = std::fs::write(
            directory.join("startup-error.log"),
            format!(
                "Quran Mushaf Reader {}\n{text}\n",
                env!("CARGO_PKG_VERSION")
            ),
        );
    }
    #[cfg(any(windows, target_os = "macos"))]
    show_startup_failure(&text);
    std::process::exit(1);
}
/// An app opened from Finder has no console, so without this a failed start
/// looks like the app never opened. The text is passed as an argument, never
/// as part of the script.
#[cfg(target_os = "macos")]
fn show_startup_failure(text: &str) {
    let script = "display alert \"Quran Mushaf Reader could not start\" message (item 1 of argv) as critical";
    let _ = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", "on run argv", "-e", script, "-e", "end run", "--"])
        .arg(format!(
            "{text}\n\nThe details are in ~/Library/Application Support/Quran Mushaf Reader/startup-error.log.\n\nتعذّر تشغيل قارئ المصحف."
        ))
        .status();
}
#[cfg(windows)]
fn show_startup_failure(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let message = windows::core::HSTRING::from(format!(
        "Quran Mushaf Reader could not start.\n\n{text}\n\nThe details are saved in SlintProfile\\startup-error.log next to the app.\n\nتعذّر تشغيل قارئ المصحف. التفاصيل محفوظة في الملف المذكور أعلاه."
    ));
    // SAFETY: a modal message box with owned, null-terminated strings and no owner window.
    unsafe {
        MessageBoxW(
            None,
            &message,
            windows::core::w!("Quran Mushaf Reader"),
            MB_OK | MB_ICONERROR,
        );
    }
}
/// When the process started, for `QR_TIMING`.
static LAUNCHED: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// With `QR_TIMING=1`, notes how long after launch a startup step finished.
fn startup_mark(step: &str) {
    if portable_render::timing_enabled() {
        let ms = LAUNCHED
            .get()
            .map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
        eprintln!("[timing] {ms:.0} ms after launch: {step}");
    }
}

fn main() {
    LAUNCHED.get_or_init(Instant::now);
    let args: Vec<_> = std::env::args_os().collect();
    #[cfg(windows)]
    if let Err(error) = gpu_choice::apply(&args) {
        startup_failed(&error.to_string());
    }
    #[cfg(not(windows))]
    let _ = &args;
    // With Mesa's default (FIFO) Vulkan presentation, GNOME 48 on Debian 13
    // stopped asking for frames partway through a page turn in a virtual
    // display. Mailbox presentation kept every turn moving, and Wayland's
    // frame requests still pace the drawing. A value set by the user wins.
    #[cfg(target_os = "linux")]
    if std::env::var_os("MESA_VK_WSI_PRESENT_MODE").is_none() {
        // SAFETY: nothing else runs yet, so no other thread reads the environment.
        unsafe { std::env::set_var("MESA_VK_WSI_PRESENT_MODE", "mailbox") };
    }
    if let Err(error) = run() {
        startup_failed(&error.to_string());
    }
}

#[cfg(test)]
mod study_text_tests {
    use super::study_markdown;

    #[test]
    fn quran_quotes_are_coloured_and_punctuation_is_literal() {
        let text = study_markdown("قال: {الحمد لله} *1. a_b\n{x\ny}", "#2c7150");
        assert!(text.contains("<font color=\"#2c7150\">\\{الحمد لله\\}</font>"));
        assert!(text.contains("\\*1\\. a\\_b"));
        // A quote across a line break is closed and reopened, never left open.
        assert_eq!(
            text.matches("<font").count(),
            text.matches("</font>").count()
        );
        // The blank line above a translation's notes stays.
        assert_eq!(
            study_markdown("a\r\n\r\nNotes", "#000000"),
            "a\r  \n\u{a0}  \nNotes"
        );
        let parsed = slint::StyledText::from_markdown(&text);
        assert!(parsed.is_ok());
        assert!(
            slint::StyledText::from_markdown(&study_markdown("[a](b) <u> # x", "#000000")).is_ok()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_pixels_outside_the_rounded_frame_become_transparent() {
        let page = slint::Rgba8Pixel::new(250, 240, 220, 255);
        let mut buffer = SharedPixelBuffer::<slint::Rgba8Pixel>::new(200, 100);
        buffer.make_mut_slice().iter_mut().for_each(|p| *p = page);
        // A 1:1 raster with a frame inset by 10 pixels.
        clear_outside_frame(&mut buffer, 200., 100., [10., 10., 180., 80.]);
        let at = |x: usize, y: usize| buffer.as_slice()[y * 200 + x];
        assert_eq!(at(100, 50), page, "the page itself is unchanged");
        assert_eq!(at(10, 50), page, "the frame's straight edge stays opaque");
        assert_eq!(at(5, 50).a, 0, "the margin is cleared");
        assert_eq!(at(100, 95).a, 0, "the margin below is cleared");
        assert_eq!(
            at(10, 10).a,
            0,
            "the square corner outside the rounded frame is cleared"
        );
        assert_eq!(at(22, 22), page, "inside the corner's curve stays opaque");
        let edge = (0..12)
            .map(|i| at(10 + i, 12).a)
            .find(|a| *a > 0 && *a < 255);
        assert!(edge.is_some(), "the rounded edge is antialiased");
        let opaque = buffer.as_slice().iter().filter(|p| **p == page).count();
        assert!(opaque > 180 * 80 - 4 * 40);
    }
    #[test]
    fn edge_only_frame_clearing_matches_every_pixel_coverage() {
        // The earlier form: the coverage of every pixel, computed in full.
        fn reference(
            pixels: &mut [slint::Rgba8Pixel],
            w: usize,
            h: usize,
            s: (f32, f32),
            f: [f32; 4],
        ) {
            let (left, top) = (f[0] * s.0, f[1] * s.1);
            let (right, bottom) = (left + f[2] * s.0, top + f[3] * s.1);
            let radius = 12. * s.0.min(s.1);
            for row in 0..h {
                let y = row as f32 + 0.5;
                let vertical = (y - top + 0.5)
                    .clamp(0., 1.)
                    .min((bottom - y + 0.5).clamp(0., 1.));
                let corner = if y < top + radius {
                    top + radius - y
                } else if y > bottom - radius {
                    y - (bottom - radius)
                } else {
                    0.
                };
                let inset = if corner > 0. {
                    radius
                        - (radius * radius - corner.min(radius).powi(2))
                            .max(0.)
                            .sqrt()
                } else {
                    0.
                };
                let (from, to) = (left + inset, right - inset);
                for col in 0..w {
                    let p = &mut pixels[row * w + col];
                    let x = col as f32 + 0.5;
                    let coverage = (x - from + 0.5)
                        .clamp(0., 1.)
                        .min((to - x + 0.5).clamp(0., 1.))
                        * vertical.max(0.);
                    if coverage < 1. {
                        p.a = (p.a as f32 * coverage).round() as u8;
                        if p.a == 0 {
                            *p = slint::Rgba8Pixel::new(0, 0, 0, 0);
                        }
                    }
                }
            }
        }
        let page = slint::Rgba8Pixel::new(250, 240, 220, 255);
        for (w, h, source, frame) in [
            (
                851usize,
                635usize,
                (680.8f32, 508.),
                [52.29f32, 4., 675.41, 503.],
            ),
            (300, 200, (240., 160.), [10.4, 3.7, 220.1, 150.2]),
            (64, 64, (64., 64.), [0., 0., 64., 64.]),
        ] {
            let mut fast = SharedPixelBuffer::<slint::Rgba8Pixel>::new(w as u32, h as u32);
            fast.make_mut_slice().iter_mut().for_each(|p| *p = page);
            let mut expected = fast.as_slice().to_vec();
            clear_outside_frame(&mut fast, source.0, source.1, frame);
            reference(
                &mut expected,
                w,
                h,
                (w as f32 / source.0, h as f32 / source.1),
                frame,
            );
            assert!(fast.as_slice() == expected.as_slice(), "{w}x{h}");
        }
    }
    #[test]
    fn page_input_accepts_local_digits_and_checks_bounds() {
        assert_eq!(page_number(" ٢٥٥ "), Some(255));
        assert_eq!(page_number("۶۰۴"), Some(604));
        assert_eq!(page_number("0"), None);
        assert_eq!(page_number("605"), None);
        assert_eq!(page_number("-1"), None);
    }
    #[test]
    fn render_slot_keeps_only_latest_request() {
        let q = Queue::default();
        let v = View {
            page: 1,
            width: 1000.,
            height: 700.,
            scale: 1.,
            dark: true,
            arabic: false,
            selection: None,
            style: reader::RenderStyle::default(),
            clock_minute: 0,
        };
        for generation in 1..100 {
            q.push(Task::Render(RenderRequest {
                navigation: false,
                from_page: 0,
                generation,
                view: v,
            }));
        }
        match q.next() {
            Some(Task::Render(r)) => assert_eq!(r.generation, 99),
            _ => panic!("Expected latest render"),
        };
        q.stop();
        assert!(q.next().is_none());
    }
}

/// The Linux and macOS copies of the native lists must stay identical.
#[cfg(all(test, windows))]
mod portable_copies {
    #[test]
    fn reciter_list_matches_the_native_one() {
        let copy = crate::portable_audio_list::RECITERS;
        assert_eq!(copy.len(), crate::audio::RECITERS.len());
        for (copy, native) in copy.iter().zip(crate::audio::RECITERS) {
            assert_eq!(
                (copy.english, copy.arabic, copy.path, copy.everyayah),
                (native.english, native.arabic, native.path, native.everyayah)
            );
        }
    }

    #[test]
    fn tafsir_book_list_matches_the_native_one() {
        let copy = &crate::portable_tafsir_library::SOURCES;
        assert_eq!(copy.len(), crate::tafsir_library::SOURCES.len());
        for (copy, native) in copy.iter().zip(&crate::tafsir_library::SOURCES) {
            assert_eq!(
                (
                    copy.id,
                    copy.resource,
                    copy.name_arabic,
                    copy.name_english,
                    copy.arabic
                ),
                (
                    native.id,
                    native.resource,
                    native.name_arabic,
                    native.name_english,
                    native.arabic
                )
            );
            assert_eq!(copy.download_issue(), native.download_issue());
        }
    }
}
