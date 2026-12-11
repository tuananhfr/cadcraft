//! PERFRECORD: records how long each frame took while the user zooms, pans and works, then
//! writes the frames to a CSV file and echoes a summary (Master V3, V3-PF-01/07/17).
//!
//! The zoom and pan lag reported on a Dell G3 (GTX 1650 + Intel UHD) could not be reproduced on
//! the development machines, and the video sent with the report is not a measurement. This gives
//! the engineer on that machine one command that measures without any tool installed: frame
//! intervals (time between the starts of two frames, what the eye sees as smoothness), the time
//! UbotCAD itself spent on each frame, how many input events each frame handled, and which
//! graphics card drew. Nothing leaves the computer: the file is written next to the logs and the
//! user decides whether to send it. No drawing name, path or content is written.
//!
//! The frame interval is measured from `egui::InputState::time` (the host's clock, also on the
//! web), so it includes waiting for the display; the time to the photon on screen needs
//! PresentMon, which the summary names when the numbers are bad.

use std::fmt::Write as _;

/// How long a recording runs unless PERFRECORD is typed again.
pub const DEFAULT_SECONDS: f64 = 60.0;
/// The longest recording asked for (a soak is a separate test; this keeps the file small).
pub const MAX_SECONDS: f64 = 600.0;
/// At most this many frames are kept (10 minutes at 240 frames a second).
pub const MAX_FRAMES: usize = 144_000;
/// A frame interval above this is a stall (Master V3 §8: no UI stall over 250 ms).
pub const STALL_MS: f64 = 250.0;
/// Master V3 §8 targets on M2: P95 frame time ≤ 20 ms (D1/D2), ≤ 33.3 ms (D3).
pub const TARGET_P95_MS: f64 = 20.0;

/// One frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Since the recording started, ms.
    pub t_ms: f64,
    /// Since the previous frame started, ms (0 for the first frame).
    pub interval_ms: f64,
    /// UbotCAD's own time in the frame (`CadApp::frame_ms`), ms; 0 on the web.
    pub cpu_ms: f64,
    /// Pointer moves, wheel steps, zoom gestures and keys in the frame.
    pub inputs: u32,
    /// The drawing's display list was being rebuilt.
    pub building: bool,
}

/// A recording in progress.
#[derive(Debug, Clone)]
pub struct Recorder {
    started: f64,
    last: Option<f64>,
    seconds: f64,
    frames: Vec<Frame>,
}

impl Recorder {
    /// Starts recording at host time `now` (seconds) for `seconds` (clamped to 1…[`MAX_SECONDS`]).
    pub fn new(now: f64, seconds: f64) -> Self {
        let seconds = if seconds.is_finite() { seconds.clamp(1.0, MAX_SECONDS) } else { DEFAULT_SECONDS };
        Recorder { started: now, last: None, seconds, frames: Vec::new() }
    }

    /// Adds the frame that started at host time `now` (seconds). Returns `true` once the recording
    /// has run its time (or is full) and should be finished.
    pub fn push(&mut self, now: f64, cpu_ms: f64, inputs: u32, building: bool) -> bool {
        let t_ms = (now - self.started) * 1000.0;
        let interval_ms = self.last.map_or(0.0, |last| (now - last) * 1000.0);
        self.last = Some(now);
        if self.frames.len() < MAX_FRAMES && t_ms.is_finite() && interval_ms.is_finite() {
            self.frames.push(Frame { t_ms, interval_ms: interval_ms.max(0.0), cpu_ms: cpu_ms.max(0.0), inputs, building });
        }
        t_ms >= self.seconds * 1000.0 || self.frames.len() >= MAX_FRAMES
    }

    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    pub fn seconds(&self) -> f64 {
        self.seconds
    }
}

/// Percentiles of a set of times.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spread {
    pub count: usize,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

impl Spread {
    /// Nearest-rank percentiles of `values` (NaN dropped).
    pub fn of(values: impl IntoIterator<Item = f64>) -> Self {
        let mut v: Vec<f64> = values.into_iter().filter(|x| x.is_finite()).collect();
        if v.is_empty() {
            return Spread::default();
        }
        v.sort_by(f64::total_cmp);
        let at = |p: f64| {
            let rank = ((p / 100.0) * v.len() as f64).ceil() as usize;
            v.get(rank.saturating_sub(1).min(v.len() - 1)).copied().unwrap_or(0.0)
        };
        Spread { count: v.len(), p50: at(50.0), p95: at(95.0), p99: at(99.0), max: v.last().copied().unwrap_or(0.0) }
    }
}

/// What a recording showed.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Summary {
    pub frames: usize,
    pub seconds: f64,
    /// Frame intervals of the frames that handled input (zooming, panning, moving the cursor):
    /// the frames the user was waiting for.
    pub active: Spread,
    /// UbotCAD's own time in those frames.
    pub active_cpu: Spread,
    /// Every frame interval.
    pub all: Spread,
    /// Frame intervals over [`STALL_MS`].
    pub stalls: usize,
}

/// Summarises `frames`. The first frame has no interval and is left out of the spreads.
pub fn summarize(frames: &[Frame]) -> Summary {
    let timed = frames.get(1..).unwrap_or(&[]);
    let active: Vec<&Frame> = timed.iter().filter(|f| f.inputs > 0).collect();
    Summary {
        frames: frames.len(),
        seconds: frames.last().map_or(0.0, |f| f.t_ms / 1000.0),
        active: Spread::of(active.iter().map(|f| f.interval_ms)),
        active_cpu: Spread::of(active.iter().map(|f| f.cpu_ms)),
        all: Spread::of(timed.iter().map(|f| f.interval_ms)),
        stalls: timed.iter().filter(|f| f.interval_ms > STALL_MS).count(),
    }
}

/// The machine and drawing facts written at the top of the file (`# key: value` lines).
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub version: String,
    pub adapter: String,
    pub adapters: Vec<String>,
    pub renderer: String,
    pub screen: String,
    pub objects: usize,
    pub display_prims: usize,
}

/// The recording as CSV: `#` comment lines with the context and the summary, then one row a frame.
pub fn csv(ctx: &Context, frames: &[Frame]) -> String {
    let s = summarize(frames);
    let mut out = String::new();
    let clean = |text: &str| text.replace(['\r', '\n'], " ");
    let _ = writeln!(out, "# UbotCAD PERFRECORD");
    let _ = writeln!(out, "# version: {}", clean(&ctx.version));
    let _ = writeln!(out, "# renderer: {}", clean(&ctx.renderer));
    let _ = writeln!(out, "# graphics: {}", clean(&ctx.adapter));
    for other in &ctx.adapters {
        let _ = writeln!(out, "# graphics available: {}", clean(other));
    }
    let _ = writeln!(out, "# screen: {}", clean(&ctx.screen));
    let _ = writeln!(out, "# objects: {}", ctx.objects);
    let _ = writeln!(out, "# display primitives: {}", ctx.display_prims);
    let _ = writeln!(out, "# frames: {} in {:.1} s; stalls over {STALL_MS} ms: {}", s.frames, s.seconds, s.stalls);
    let line =
        |name: &str, sp: &Spread| format!("# {name}: n={} p50={:.1} p95={:.1} p99={:.1} max={:.1} ms", sp.count, sp.p50, sp.p95, sp.p99, sp.max);
    let _ = writeln!(out, "{}", line("frame interval while working", &s.active));
    let _ = writeln!(out, "{}", line("UbotCAD time while working", &s.active_cpu));
    let _ = writeln!(out, "{}", line("frame interval, all frames", &s.all));
    let _ = writeln!(out, "t_ms,interval_ms,cpu_ms,inputs,building");
    for f in frames {
        let _ = writeln!(out, "{:.2},{:.2},{:.2},{},{}", f.t_ms, f.interval_ms, f.cpu_ms, f.inputs, u8::from(f.building));
    }
    out
}

/// The file name for a recording made at `stamp` (`YYYYMMDD-HHMMSS`).
pub fn file_name(stamp: &str) -> String {
    let stamp: String = stamp.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    format!("perfrecord-{stamp}.csv")
}

/// Parses PERFRECORD's argument: a number of seconds, or nothing for [`DEFAULT_SECONDS`].
pub fn parse_seconds(arg: Option<&str>) -> Result<f64, String> {
    match arg.map(str::trim).filter(|a| !a.is_empty()) {
        None => Ok(DEFAULT_SECONDS),
        Some(a) => match a.parse::<f64>() {
            Ok(v) if v.is_finite() && v >= 1.0 && v <= MAX_SECONDS => Ok(v),
            _ => Err(crate::tf!("Seconds to record: a number from 1 to {max}.", max = MAX_SECONDS)),
        },
    }
}

impl crate::CadApp {
    /// PERFRECORD: starts a recording of `seconds` (default [`DEFAULT_SECONDS`]), or stops the one
    /// running and writes it.
    pub(crate) fn perf_record(&mut self, seconds: Option<f64>) -> Result<serde_json::Value, String> {
        if self.perf_rec.is_some() {
            return Ok(self.perf_finish());
        }
        let seconds = match seconds {
            Some(s) => parse_seconds(Some(&s.to_string()))?,
            None => DEFAULT_SECONDS,
        };
        let now = self.command_context.input(|i| i.time);
        self.perf_rec = Some(Recorder::new(now, seconds));
        self.session.echo(crate::tf!(
            "Recording frame times for {seconds} s: zoom, pan and work as usual. Type PERFRECORD again to stop early.",
            seconds = seconds
        ));
        self.command_context.request_repaint();
        Ok(serde_json::json!({"recording": true, "seconds": seconds}))
    }

    /// Adds the frame just drawn to the recording; finishes it once its time is up.
    pub(crate) fn perf_frame(&mut self, ctx: &egui::Context) {
        let Some(rec) = &mut self.perf_rec else { return };
        let (now, inputs) = ctx.input(|i| {
            let inputs = i
                .events
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        egui::Event::PointerMoved(_)
                            | egui::Event::MouseMoved(_)
                            | egui::Event::MouseWheel { .. }
                            | egui::Event::Zoom(_)
                            | egui::Event::Rotate(_)
                            | egui::Event::PointerButton { .. }
                            | egui::Event::Key { .. }
                            | egui::Event::Touch { .. }
                    )
                })
                .count();
            (i.time, u32::try_from(inputs).unwrap_or(u32::MAX))
        });
        if rec.push(now, self.frame_ms, inputs, self.canvas.building()) {
            self.perf_finish();
        }
        // Keep frames coming while recording, so idle time shows as idle frames and not as gaps.
        ctx.request_repaint();
    }

    /// Writes the recording where the host keeps reports; its path, or `None` (the web, no folder,
    /// or an error, which is echoed).
    #[cfg(not(target_arch = "wasm32"))]
    fn perf_write(&mut self, ctx: &Context, frames: &[Frame]) -> Option<String> {
        let dir = self.services.reports_dir.clone()?;
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let stamp = format!("{}{:02}", crate::autosave::utc(secs).replace(['-', ':'], "").replace(' ', "-"), secs % 60);
        let path = dir.join(file_name(&stamp));
        match std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&path, csv(ctx, frames))) {
            Ok(()) => {
                self.session.echo(crate::tf!(
                    "Saved to {path}. It holds frame times and the graphics card's name, no drawing: send it with the report if you choose.",
                    path = path.display()
                ));
                if let Some(show) = &self.services.show_file {
                    show(&path);
                }
                Some(path.display().to_string())
            }
            Err(error) => {
                self.session.echo(crate::tf!("The recording could not be saved: {error}", error = error));
                None
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn perf_write(&mut self, _ctx: &Context, _frames: &[Frame]) -> Option<String> {
        None
    }

    /// Ends the recording: echoes the summary and writes the CSV where the host keeps reports.
    fn perf_finish(&mut self) -> serde_json::Value {
        let Some(rec) = self.perf_rec.take() else { return serde_json::Value::Null };
        let frames = rec.frames();
        let s = summarize(frames);
        let ctx = Context {
            version: env!("CARGO_PKG_VERSION").to_string(),
            adapter: self.canvas.gpu_adapter.clone().unwrap_or_default(),
            adapters: self.gpu_adapters.clone(),
            renderer: if self.canvas.gpu.is_some() { "gpu".into() } else { "cpu".into() },
            screen: self.command_context.input(|i| {
                let r = i.viewport_rect();
                format!("{:.0}x{:.0} points at {:.2} pixels per point", r.width(), r.height(), i.pixels_per_point())
            }),
            objects: self.session.doc().map(|d| d.entity_count()).unwrap_or(0),
            display_prims: self.canvas.list.as_ref().map_or(0, |l| l.prims.len()),
        };
        self.session.echo(crate::tf!(
            "Recorded {frames} frames in {seconds} s. While working: half the frames took {p50} ms or less, 95% {p95} ms or less (target {target} ms); {stalls} stalls over {stall} ms.",
            frames = s.frames,
            seconds = format!("{:.0}", s.seconds),
            p50 = format!("{:.1}", s.active.p50),
            p95 = format!("{:.1}", s.active.p95),
            target = TARGET_P95_MS,
            stalls = s.stalls,
            stall = STALL_MS
        ));
        if s.active.count == 0 {
            self.session.echo(crate::tl!("No zoom, pan or cursor movement was recorded: record again while working in the drawing."));
        }
        let written = self.perf_write(&ctx, frames);
        serde_json::json!({
            "frames": s.frames,
            "seconds": s.seconds,
            "workingP50Ms": s.active.p50,
            "workingP95Ms": s.active.p95,
            "workingP99Ms": s.active.p99,
            "stalls": s.stalls,
            "file": written,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(intervals: &[(f64, u32)]) -> Vec<Frame> {
        let mut rec = Recorder::new(10.0, 600.0);
        let mut now = 10.0;
        rec.push(now, 1.0, 0, false);
        for &(ms, inputs) in intervals {
            now += ms / 1000.0;
            rec.push(now, ms / 4.0, inputs, false);
        }
        rec.frames().to_vec()
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let s = Spread::of((1..=100).map(f64::from));
        assert_eq!((s.count, s.p50, s.p95, s.p99, s.max), (100, 50.0, 95.0, 99.0, 100.0));
        assert_eq!(Spread::of([f64::NAN, 3.0]).count, 1);
        assert_eq!(Spread::of([]), Spread::default());
    }

    #[test]
    fn working_frames_are_summarised_apart_and_stalls_counted() {
        // 90 idle frames at 16.7 ms, 10 working frames at 40 ms, one 300 ms stall while working.
        let mut list: Vec<(f64, u32)> = vec![(16.7, 0); 90];
        list.extend(vec![(40.0, 3); 10]);
        list.push((300.0, 1));
        let s = summarize(&frames(&list));
        assert_eq!(s.frames, 102);
        assert_eq!(s.active.count, 11);
        assert!((s.active.p50 - 40.0).abs() < 1e-6, "{s:?}");
        assert!((s.active.max - 300.0).abs() < 1e-6);
        assert_eq!(s.stalls, 1);
        assert!((s.all.p50 - 16.7).abs() < 1e-6);
    }

    #[test]
    fn a_recording_stops_after_its_time() {
        let mut rec = Recorder::new(0.0, 2.0);
        assert!(!rec.push(0.0, 1.0, 0, false));
        assert!(!rec.push(1.0, 1.0, 0, false));
        assert!(rec.push(2.0, 1.0, 0, false));
        assert_eq!(Recorder::new(0.0, f64::NAN).seconds(), DEFAULT_SECONDS);
        assert_eq!(Recorder::new(0.0, 1e9).seconds(), MAX_SECONDS);
    }

    #[test]
    fn the_csv_has_no_drawing_names_and_one_row_a_frame() {
        let f = frames(&[(16.0, 1), (17.0, 0)]);
        let ctx = Context { version: "0.10.60".into(), adapter: "GTX 1650\n(Dx12)".into(), objects: 12, ..Context::default() };
        let text = csv(&ctx, &f);
        assert!(text.contains("# graphics: GTX 1650 (Dx12)"));
        assert_eq!(text.lines().filter(|l| !l.starts_with('#')).count(), 1 + f.len());
        assert!(text.contains("t_ms,interval_ms,cpu_ms,inputs,building"));
    }

    #[test]
    fn seconds_are_checked() {
        assert_eq!(parse_seconds(None), Ok(DEFAULT_SECONDS));
        assert_eq!(parse_seconds(Some(" 30 ")), Ok(30.0));
        assert!(parse_seconds(Some("0")).is_err());
        assert!(parse_seconds(Some("abc")).is_err());
        assert!(parse_seconds(Some("1e9")).is_err());
        assert_eq!(file_name("20261211-101500/../x"), "perfrecord-20261211-101500x.csv");
    }
}
