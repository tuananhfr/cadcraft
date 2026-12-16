//! DRAWING.CHECK: the self-test an agent runs on what it drew. It finds wall gaps and overlaps,
//! openings off their wall, door swings that clash, texts that collide, rooms that are too small,
//! dimension texts that do not match what they measure, wall ends that touch nothing, walls
//! that run at an odd angle, wall outlines left open, openings against a corner, rooms whose
//! boundary is not the walls around them, dimensions that measure nothing and objects edited by
//! hand away from where their tag puts them, overall dimensions that are not the sum of their
//! chain, grid labels repeated or using a skipped letter, stairs too steep to climb, sections and
//! elevations drawn before the plans changed, elements on no plan, members whose mark the member
//! schedule lacks, beams that rest on nothing and columns with no column under them; with a
//! drafting standard, also objects off its layers, layers that differ from it and rooms under its
//! minimum areas.
//! `arch.apply` runs it over its bbox.

pub(super) mod axes;
mod chains;
mod dims;
mod grid;
mod openings;
mod rooms;
mod sections;
mod stairs;
pub(super) mod stale;
mod standard;
mod structure;
mod texts;
mod walls;

use std::collections::{BTreeMap, HashSet};

use cadcraft_doc::{Drawing, Handle};
use cadcraft_geom::{Bounds2, Vec2};
use cadcraft_render::paper::insunits_mm;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{opening, wall};
use crate::cmd::inquiry::budget::{Budget, READ_LIMIT};
use crate::cmd::{CommandSpec, bad, point_value};
use crate::{Result, Session};
pub(crate) use standard::CheckStandard;

const ID: &str = "drawing.check";

const PARAMS: &str = "{window?: [[x,y],[x,y]] (crossing), handles?: [hex], rules?: [WALL_GAP | WALL_OVERLAP | OPENING_OFF_WALL | \
                      DOOR_SWING_CLASH | TEXT_OVERLAP | ROOM_TOO_SMALL | DIM_MISMATCH | WALL_END_FREE | WALL_ANGLE | WALL_OPEN_END | OPENING_AT_CORNER | ROOM_BOUNDARY_MISMATCH | DIM_OFF_GEOMETRY | LAYER_NONSTANDARD | LAYER_PROPS | ROOM_AREA_MIN | DIM_CHAIN_SUM | GRID_LABEL | ARCH_STALE | STAIR_RISER | SECTION_STALE | SECTION_UNPLACED | MARK_UNKNOWN | BEAM_UNSUPPORTED | COLUMN_STACK] (default all), \
                      room_min? (m², default 2), standard?: {id, layers: [{name, color, linetype?, lineweight? (mm), plot?}], \
                      room_min?: [{names, min_m2, source}], grid_skip?: [letter] (GRID_LABEL, default [\"I\", \"O\"])} (set by pi-core; LAYER_NONSTANDARD, LAYER_PROPS and ROOM_AREA_MIN run only with it)} \
                      → {findings: [{code, severity: error|warning, at, handles, message}], checked, dropped?, \
                      rules: {CODE: pass|fail|warn|na|not_tested}}: errors first, under 20,000 bytes. \
                      The rules check geometry and drafting only (BEAM_UNSUPPORTED: a beam end, concept beams too, on no column \
                      drawn, tagged or the user's own, wall or beam); a clean report is no structural check";

/// The smallest room area, in m², that is not reported. Below it a room is a closet or a WC at
/// best, and more often a boundary or a wall drawn in the wrong place; a warning, not an error.
pub(crate) const ROOM_MIN_M2: f64 = 2.0;

/// Findings kept per rule before the output is fitted: more than ever fit in [`READ_LIMIT`].
const MAX_KEPT: usize = 400;

/// Handles listed on one finding.
const MAX_HANDLES: usize = 16;

/// Most handles a caller may pass.
const MAX_SCOPE_HANDLES: usize = 100_000;

pub(super) fn spec() -> CommandSpec {
    CommandSpec::new(ID, "Check Drawing", run).params(PARAMS).noundo()
}

/// One kind of finding, in the order findings are listed within a severity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rule {
    WallGap,
    WallOverlap,
    OpeningOffWall,
    DoorSwingClash,
    TextOverlap,
    RoomTooSmall,
    DimMismatch,
    WallEndFree,
    WallAngle,
    WallOpenEnd,
    OpeningAtCorner,
    RoomBoundaryMismatch,
    DimOffGeometry,
    LayerNonstandard,
    LayerProps,
    RoomAreaMin,
    DimChainSum,
    GridLabel,
    ArchStale,
    StairRiser,
    SectionStale,
    SectionUnplaced,
    MarkUnknown,
    BeamUnsupported,
    ColumnStack,
}

impl Rule {
    pub(crate) const ALL: [Rule; 25] = [
        Rule::WallGap,
        Rule::WallOverlap,
        Rule::OpeningOffWall,
        Rule::DoorSwingClash,
        Rule::TextOverlap,
        Rule::RoomTooSmall,
        Rule::DimMismatch,
        Rule::WallEndFree,
        Rule::WallAngle,
        Rule::WallOpenEnd,
        Rule::OpeningAtCorner,
        Rule::RoomBoundaryMismatch,
        Rule::DimOffGeometry,
        Rule::LayerNonstandard,
        Rule::LayerProps,
        Rule::RoomAreaMin,
        Rule::DimChainSum,
        Rule::GridLabel,
        Rule::ArchStale,
        Rule::StairRiser,
        Rule::SectionStale,
        Rule::SectionUnplaced,
        Rule::MarkUnknown,
        Rule::BeamUnsupported,
        Rule::ColumnStack,
    ];

    fn code(self) -> &'static str {
        match self {
            Rule::WallGap => "WALL_GAP",
            Rule::WallOverlap => "WALL_OVERLAP",
            Rule::OpeningOffWall => "OPENING_OFF_WALL",
            Rule::DoorSwingClash => "DOOR_SWING_CLASH",
            Rule::TextOverlap => "TEXT_OVERLAP",
            Rule::RoomTooSmall => "ROOM_TOO_SMALL",
            Rule::DimMismatch => "DIM_MISMATCH",
            Rule::WallEndFree => "WALL_END_FREE",
            Rule::WallAngle => "WALL_ANGLE",
            Rule::WallOpenEnd => "WALL_OPEN_END",
            Rule::OpeningAtCorner => "OPENING_AT_CORNER",
            Rule::RoomBoundaryMismatch => "ROOM_BOUNDARY_MISMATCH",
            Rule::DimOffGeometry => "DIM_OFF_GEOMETRY",
            Rule::LayerNonstandard => "LAYER_NONSTANDARD",
            Rule::LayerProps => "LAYER_PROPS",
            Rule::RoomAreaMin => "ROOM_AREA_MIN",
            Rule::DimChainSum => "DIM_CHAIN_SUM",
            Rule::GridLabel => "GRID_LABEL",
            Rule::ArchStale => "ARCH_STALE",
            Rule::StairRiser => "STAIR_RISER",
            Rule::SectionStale => "SECTION_STALE",
            Rule::SectionUnplaced => "SECTION_UNPLACED",
            Rule::MarkUnknown => "MARK_UNKNOWN",
            Rule::BeamUnsupported => "BEAM_UNSUPPORTED",
            Rule::ColumnStack => "COLUMN_STACK",
        }
    }

    /// A view goes stale from a change anywhere on its plans, and its title lies outside the
    /// plans, so no window or handles of the change would ever hold it.
    fn ignores_scope(self) -> bool {
        self == Rule::SectionStale
    }

    /// Rules judged against the drafting standard: without one there is nothing to judge.
    fn needs_standard(self) -> bool {
        matches!(self, Rule::LayerNonstandard | Rule::LayerProps | Rule::RoomAreaMin)
    }

    fn is_error(self) -> bool {
        !matches!(
            self,
            Rule::TextOverlap
                | Rule::RoomTooSmall
                | Rule::WallEndFree
                | Rule::WallAngle
                | Rule::OpeningAtCorner
                | Rule::RoomBoundaryMismatch
                | Rule::DimOffGeometry
                | Rule::LayerNonstandard
                | Rule::LayerProps
                | Rule::RoomAreaMin
                | Rule::DimChainSum
                | Rule::GridLabel
                | Rule::ArchStale
                | Rule::StairRiser
                | Rule::SectionStale
                | Rule::SectionUnplaced
                | Rule::BeamUnsupported
                | Rule::ColumnStack
        )
    }
}

/// Where the check looks: findings located in `window`, about at least one of `handles`.
pub(crate) struct Scope {
    window: Option<Bounds2>,
    handles: Option<HashSet<Handle>>,
}

impl Scope {
    /// What a batch drew: findings in its bbox that are about one of its own objects.
    pub(crate) fn batch(window: Bounds2, handles: HashSet<Handle>) -> Scope {
        Scope { window: Some(window), handles: Some(handles) }
    }

    /// Whether an object with these bounds is looked at.
    fn meets(&self, b: &Bounds2) -> bool {
        self.window.is_none_or(|w| b.intersects(&w))
    }

    fn has(&self, h: Handle) -> bool {
        self.handles.as_ref().is_none_or(|set| set.contains(&h))
    }

    fn covers(&self, h: Handle, b: &Bounds2) -> bool {
        self.has(h) && self.meets(b)
    }

    fn holds(&self, at: Vec2, handles: &[Handle]) -> bool {
        // A finding on the window's edge (a wall end at the bbox of the batch that drew it) is in.
        let inside = self.window.is_none_or(|w| w.expand(1e-6 * (1.0 + w.width().max(w.height()))).contains(at));
        inside && self.handles.as_ref().is_none_or(|set| handles.iter().any(|h| set.contains(h)))
    }
}

struct Finding {
    rule: Rule,
    at: Vec2,
    handles: Vec<Handle>,
    message: String,
}

impl Finding {
    fn json(&self) -> Value {
        json!({
            "code": self.rule.code(),
            "severity": if self.rule.is_error() { "error" } else { "warning" },
            "at": [num(self.at.x), num(self.at.y)],
            "handles": self.handles.iter().map(|h| h.hex()).collect::<Vec<_>>(),
            "message": self.message,
        })
    }
}

/// The findings of one check, and the objects it looked at.
pub(super) struct Report<'a> {
    scope: &'a Scope,
    kept: Vec<Finding>,
    per_rule: BTreeMap<Rule, usize>,
    found: usize,
    examined: HashSet<Handle>,
}

impl<'a> Report<'a> {
    fn new(scope: &'a Scope) -> Self {
        Report { scope, kept: Vec::new(), per_rule: BTreeMap::new(), found: 0, examined: HashSet::new() }
    }

    /// Count `h` as checked when it is in scope.
    pub(super) fn examine(&mut self, h: Handle, b: &Bounds2) {
        if self.scope.covers(h, b) {
            self.examined.insert(h);
        }
    }

    pub(super) fn meets(&self, b: &Bounds2) -> bool {
        self.scope.meets(b)
    }

    /// Whether `h` is among the handles looked at, wherever it lies.
    pub(super) fn has(&self, h: Handle) -> bool {
        self.scope.has(h)
    }

    /// A point of `b` within the window looked at, where a finding about objects reaching
    /// beyond it is placed.
    pub(super) fn anchor(&self, b: &Bounds2) -> Vec2 {
        match self.scope.window {
            Some(w) if w.intersects(b) => Bounds2 { min: b.min.max(w.min), max: b.max.min(w.max) }.center(),
            _ => b.center(),
        }
    }

    /// Whether an object made of `handles` within `b` is looked at.
    pub(super) fn covers(&self, handles: &[Handle], b: &Bounds2) -> bool {
        self.scope.meets(b) && handles.iter().any(|h| self.scope.has(*h))
    }

    /// Record a finding in scope, or of a rule that ignores it. The message is only written for
    /// findings that are kept: a drawing of overlapping texts has millions.
    pub(super) fn add(&mut self, rule: Rule, at: Vec2, handles: &[Handle], message: impl FnOnce() -> String) {
        if !rule.ignores_scope() && !self.scope.holds(at, handles) {
            return;
        }
        self.found += 1;
        let n = self.per_rule.entry(rule).or_insert(0);
        *n += 1;
        if *n <= MAX_KEPT {
            self.kept.push(Finding { rule, at, handles: handles.iter().take(MAX_HANDLES).copied().collect(), message: message() });
        }
    }

    /// Every rule's outcome, so a compliance report can tell a rule that passed from one never run
    /// (PIH STD-20).
    fn rule_status(&self, ran: &[Rule], standard: bool) -> Value {
        let status = |r: Rule| match self.per_rule.get(&r) {
            _ if !ran.contains(&r) => "not_tested",
            _ if r.needs_standard() && !standard => "na",
            Some(n) if *n > 0 && r.is_error() => "fail",
            Some(n) if *n > 0 => "warn",
            _ => "pass",
        };
        Value::Object(Rule::ALL.into_iter().map(|r| (r.code().to_string(), json!(status(r)))).collect())
    }

    /// The findings as JSON of at most `limit` bytes, with each rule's outcome when `rules` is given.
    fn finish(self, limit: usize, rules: Option<Value>) -> Value {
        let mut kept = self.kept;
        kept.sort_by_key(|f| (!f.rule.is_error(), f.rule));
        let mut items: Vec<Value> = kept.iter().map(Finding::json).collect();
        let checked = self.examined.len();
        let frame = json!({"findings": [], "checked": checked, "dropped": self.found, "rules": rules}).to_string().len();
        Budget::new(limit).fit(&mut items, frame);
        let dropped = self.found.saturating_sub(items.len());
        let mut out = json!({"findings": items, "checked": checked});
        if dropped > 0 {
            out["dropped"] = json!(dropped);
        }
        if let Some(rules) = rules {
            out["rules"] = rules;
        }
        out
    }
}

/// Run `rules` over the drawing's model space within `scope`, reported in at most `limit` bytes;
/// `room_min` is in m². The rules of the drafting standard run only when it is given. With
/// `rule_status` the report also says how each rule came out.
pub(crate) fn check(
    doc: &Drawing,
    scope: &Scope,
    rules: &[Rule],
    room_min: f64,
    standard: Option<&CheckStandard>,
    limit: usize,
    rule_status: bool,
) -> Value {
    let mut report = Report::new(scope);
    let on = |r: Rule| rules.contains(&r);
    let shapes = wall::shapes(doc);
    let faces = wall::wall_faces(doc);
    let per_mm = 1.0 / insunits_mm(doc.header.i64("INSUNITS", 0)).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(1.0);
    if on(Rule::WallGap) || on(Rule::WallOverlap) {
        walls::examine(&faces, &mut report);
    }
    let existing = if on(Rule::WallGap) || on(Rule::WallEndFree) { walls::existing(doc, &shapes, per_mm) } else { Vec::new() };
    if on(Rule::WallGap) {
        walls::gaps(&shapes, &faces, &existing, per_mm, &mut report);
    }
    if on(Rule::WallOverlap) {
        walls::overlaps(&shapes, &faces, per_mm, &mut report);
    }
    if on(Rule::WallEndFree) {
        walls::free_ends_alone(doc, &shapes, &faces, &existing, per_mm, &mut report);
    }
    if on(Rule::WallAngle) {
        walls::odd_angles(&shapes, &faces, per_mm, &mut report);
    }
    if on(Rule::WallOpenEnd) {
        walls::open_ends(doc, &shapes, &faces, per_mm, &mut report);
    }
    if on(Rule::OpeningOffWall) || on(Rule::DoorSwingClash) || on(Rule::OpeningAtCorner) {
        let members = opening::members(doc, &shapes);
        if on(Rule::OpeningOffWall) {
            openings::off_wall(doc, &shapes, &members, &mut report);
        }
        if on(Rule::DoorSwingClash) {
            openings::swing_clashes(doc, &members, &faces, &mut report);
        }
        if on(Rule::OpeningAtCorner) {
            openings::at_corners(doc, &shapes, &members, &faces, per_mm, &mut report);
        }
    }
    if on(Rule::TextOverlap) {
        texts::overlaps(doc, &faces, &mut report);
    }
    if on(Rule::RoomTooSmall) {
        rooms::too_small(doc, room_min, &mut report);
    }
    if on(Rule::RoomBoundaryMismatch) {
        rooms::boundary_mismatches(doc, &shapes, &faces, per_mm, &mut report);
    }
    if on(Rule::DimMismatch) {
        dims::mismatches(doc, &mut report);
    }
    if on(Rule::DimOffGeometry) {
        dims::off_geometry(doc, per_mm, &mut report);
    }
    if on(Rule::DimChainSum) {
        chains::sums(doc, per_mm, &mut report);
    }
    if on(Rule::GridLabel) {
        let default = axes::DEFAULT_SKIP.map(String::from);
        axes::labels(doc, standard.and_then(CheckStandard::grid_skip).unwrap_or(default.as_slice()), &mut report);
    }
    if let Some(given) = standard {
        if on(Rule::LayerNonstandard) || on(Rule::LayerProps) {
            standard::layers(doc, given, on(Rule::LayerNonstandard), on(Rule::LayerProps), &mut report);
        }
        if on(Rule::RoomAreaMin) {
            standard::room_areas(doc, given, &mut report);
        }
    }
    if on(Rule::ArchStale) {
        stale::report(doc, &mut report);
    }
    if on(Rule::StairRiser) {
        stairs::steep(doc, &mut report);
    }
    if on(Rule::SectionStale) {
        sections::stale(doc, &mut report);
    }
    if on(Rule::SectionUnplaced) {
        sections::unplaced(doc, &mut report);
    }
    if on(Rule::MarkUnknown) {
        structure::unknown_marks(doc, &mut report);
    }
    if on(Rule::BeamUnsupported) {
        structure::unsupported_beams(doc, &mut report);
    }
    if on(Rule::ColumnStack) {
        structure::unstacked_columns(doc, &mut report);
    }
    let status = rule_status.then(|| report.rule_status(rules, standard.is_some()));
    report.finish(limit, status)
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let none = json!({});
    let p = if p.is_null() { &none } else { p };
    let Some(fields) = p.as_object() else { return Err(bad(ID, "the parameters must be an object")) };
    if let Some(k) = fields.keys().find(|k| !["window", "handles", "rules", "room_min", "standard"].contains(&k.as_str())) {
        return Err(bad(ID, format!("unknown parameter `{k}`")));
    }
    let scope = Scope { window: window(p)?, handles: handles(p)? };
    let rules = rules(p)?;
    let room_min = match p.get("room_min").filter(|v| !v.is_null()) {
        None => ROOM_MIN_M2,
        Some(v) => v.as_f64().filter(|m| m.is_finite() && *m >= 0.0).ok_or_else(|| bad(ID, "`room_min` must be zero or a positive number of m²"))?,
    };
    let standard = check_standard(p)?;
    Ok(check(s.doc()?, &scope, &rules, room_min, standard.as_ref(), READ_LIMIT, true))
}

fn check_standard(p: &Value) -> Result<Option<CheckStandard>> {
    let Some(v) = p.get("standard").filter(|v| !v.is_null()) else { return Ok(None) };
    let standard = CheckStandard::deserialize(v).map_err(|e| bad(ID, format!("`standard`: {e}")))?;
    standard.validate(ID, "standard")?;
    Ok(Some(standard))
}

fn window(p: &Value) -> Result<Option<Bounds2>> {
    p.get("window")
        .filter(|v| !v.is_null())
        .map(|w| {
            let corners: Option<Vec<Vec2>> = w.as_array().filter(|a| a.len() == 2).and_then(|a| a.iter().map(point_value).collect());
            match corners.as_deref() {
                Some([a, b]) => Ok(Bounds2::new(*a, *b)),
                _ => Err(bad(ID, "`window` must be two corner points [[x0, y0], [x1, y1]]")),
            }
        })
        .transpose()
}

fn handles(p: &Value) -> Result<Option<HashSet<Handle>>> {
    let Some(v) = p.get("handles").filter(|v| !v.is_null()) else { return Ok(None) };
    let list = v.as_array().filter(|a| a.len() <= MAX_SCOPE_HANDLES).ok_or_else(|| bad(ID, "`handles` must be a list of handles"))?;
    list.iter()
        .map(|h| h.as_str().and_then(Handle::parse_hex).ok_or_else(|| bad(ID, format!("`handles` holds {h}, which is not a handle"))))
        .collect::<Result<HashSet<_>>>()
        .map(Some)
}

fn rules(p: &Value) -> Result<Vec<Rule>> {
    let Some(v) = p.get("rules").filter(|v| !v.is_null()) else { return Ok(Rule::ALL.to_vec()) };
    let list = v.as_array().ok_or_else(|| bad(ID, "`rules` must be a list of rule codes"))?;
    list.iter()
        .map(|r| {
            let code = r.as_str().unwrap_or_default();
            Rule::ALL.into_iter().find(|rule| rule.code() == code).ok_or_else(|| {
                let codes = Rule::ALL.map(Rule::code).join(", ");
                bad(ID, format!("`rules` holds {r}, which is not a rule; the rules are {codes}"))
            })
        })
        .collect()
}

/// A coordinate or length to three decimals, for output and messages.
fn num(v: f64) -> f64 {
    if v.is_finite() { (v * 1000.0).round() / 1000.0 } else { 0.0 }
}

/// A text cut to a length a message can quote.
fn quote(s: &str) -> String {
    const CAP: usize = 40;
    let s = s.trim();
    if s.chars().count() <= CAP { s.to_string() } else { format!("{}…", s.chars().take(CAP).collect::<String>()) }
}
