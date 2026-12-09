//! File deletion motion ported from Atlas:
//!
//! 1. **Departing item spring fade-out** (Atlas `PresenceMotion`): when items disappear from the
//!    current folder listing, their snapshots stay visible underneath surviving items
//!    (non-interactive, no hover/selection/cursor) and fade `1.0 -> 0.0` via a critically-damped
//!    spring (`omega = 32.0 rad/s`, `zeta = 1.0`, epsilon `0.001`).
//! 2. **Surviving neighbors FLIP reflow** (Atlas `RowMotion` & `GridMotion`): surviving Details /
//!    Columns rows smoothly spring-slide (`omega = 32.0`, `zeta = 1.0`, epsilon `0.1 px`) into
//!    vacated slots, and surviving Icons/Grid tiles smoothly 2D-glide over `180 ms` with
//!    `ease_out_quart`. Rapid consecutive deletes retarget mid-flight seamlessly.
//! 3. **Sidebar Recycle Bin pulse** (Atlas `ActionPulse`): a crisp `140 ms` `ease_out_quart`
//!    accent pulse on the sidebar Recycle Bin row and icon rail whenever items are recycled.
//!
//! Every visual resets instantaneously on folder switch, view mode change, filter change, scroll,
//! resize, or when animations are disabled (`crate::motion::enabled() == false`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use arke_core::Entry;
use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, RenderImage, SharedString, Style, Window,
    div, point, prelude::*, px, size,
};
use parking_lot::Mutex;

use super::ViewMode;
use super::layout;
use super::view::cells::entry_visual;
use crate::theme;

/// Critically-damped natural frequency (rad/s) matching Atlas's `TABLE_SPRING` / `ROW_REORDER_SPRING`.
const SPRING_OMEGA: f32 = 32.0;
/// 2D FLIP glide duration for grid tiles matching Atlas's `GridMotion::DURATION`.
const GRID_GLIDE_SECS: f32 = 0.180;
/// Sidebar Recycle Bin acknowledgement pulse duration matching Atlas's `ActionPulse`.
const RECYCLE_PULSE_SECS: f32 = 0.140;
/// Peak opacity of the Recycle Bin pulse overlay (matching Atlas's `0.65`).
const RECYCLE_PULSE_PEAK: f32 = 0.65;
/// Maximum delta integrated in one step so suspended windows never skip abruptly.
const MAX_DT_SECS: f32 = 0.25;
/// Opacity settle epsilon matching Atlas's `RetainedSpring::sample_unit`.
const UNIT_EPSILON: f32 = 0.001;
/// Pixel settle epsilon matching Atlas's `RetainedSpring::sample_with_config`.
const PX_EPSILON: f32 = 0.1;
/// Maximum number of departing ghosts kept simultaneously in a single viewport.
const MAX_GHOSTS: usize = 48;

/// Quartic ease-out curve matching Atlas's `ease_out_quart`: `1 - (1 - t)^4`.
pub(crate) fn ease_out_quart(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(4)
}

/// Analytical critically-damped spring (`zeta = 1.0`, `omega = 32.0 rad/s`).
#[derive(Clone, Copy, Debug)]
struct Spring1D {
    position: f32,
    velocity: f32,
    target: f32,
    sampled_at: Instant,
}

impl Spring1D {
    const fn new(value: f32, target: f32, now: Instant) -> Self {
        Self {
            position: value,
            velocity: 0.0,
            target,
            sampled_at: now,
        }
    }

    /// Advances the spring to `now` toward `target`. Returns `(value, still_active)`.
    fn sample(&mut self, target: f32, epsilon: f32, now: Instant) -> (f32, bool) {
        let elapsed = now.saturating_duration_since(self.sampled_at).as_secs_f32();
        let dt = if elapsed > MAX_DT_SECS { 0.0 } else { elapsed };
        if dt > 0.0 {
            let x0 = self.position - self.target;
            let decay = (-SPRING_OMEGA * dt).exp();
            let slope = self.velocity + SPRING_OMEGA * x0;
            self.position = self.target + decay * (x0 + slope * dt);
            self.velocity = decay * (self.velocity - SPRING_OMEGA * slope * dt);
        }
        self.sampled_at = now;
        self.target = target;
        let settled =
            (self.position - target).abs() <= epsilon && self.velocity.abs() <= epsilon * SPRING_OMEGA;
        if settled {
            self.position = target;
            self.velocity = 0.0;
            (target, false)
        } else {
            (self.position, true)
        }
    }
}

/// 2D FLIP glide for a grid tile (`180 ms`, `ease_out_quart`).
#[derive(Clone, Copy, Debug)]
struct GridGlide {
    start_dx: f32,
    start_dy: f32,
    started_at: Instant,
}

impl GridGlide {
    fn sample(&self, now: Instant) -> ((f32, f32), bool) {
        let t = now.saturating_duration_since(self.started_at).as_secs_f32() / GRID_GLIDE_SECS;
        if t >= 1.0 {
            return ((0.0, 0.0), false);
        }
        let factor = 1.0 - ease_out_quart(t);
        ((self.start_dx * factor, self.start_dy * factor), true)
    }
}

/// Snapshot of a departing item captured right before it leaves the directory model.
#[derive(Clone)]
pub(crate) struct RemovedItem {
    pub(crate) name: Arc<str>,
    pub(crate) shown_name: SharedString,
    pub(crate) entry: Entry,
    pub(crate) image: Option<Arc<RenderImage>>,
    pub(crate) is_grid: bool,
    pub(crate) tile_image: Pixels,
    pub(crate) tile_icon: Pixels,
    pub(crate) ui_scale: f32,
}

struct DepartingGhost {
    item: RemovedItem,
    bounds: Bounds<Pixels>,
    opacity: Spring1D,
}

/// Presentation epoch: changing folder, view mode, or filter resets all delete animations;
/// scrolling or resizing snaps running slides so items never smear across the viewport.
#[derive(Clone, PartialEq, Eq, Default)]
pub(crate) struct DeleteEpoch {
    pub(crate) folder: Option<PathBuf>,
    pub(crate) view_mode: ViewMode,
    pub(crate) filter: String,
    pub(crate) scroll_y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

#[derive(Default)]
struct DeleteMotionState {
    epoch: DeleteEpoch,
    /// Last painted window-space bounds of each visible item in the current folder.
    drawn: HashMap<Arc<str>, Bounds<Pixels>>,
    /// Pre-delete window-space positions captured when items are removed; consumed on the next
    /// prepaint so surviving neighbors smoothly slide from their old coordinates.
    before: Option<(HashMap<Arc<str>, (f32, f32)>, bool)>,
    /// Active vertical spring offsets (`dy`) for surviving Details/Columns rows.
    row_slides: HashMap<Arc<str>, Spring1D>,
    /// Active 2D FLIP glides `(dx, dy)` for surviving Icons/Grid tiles.
    grid_glides: HashMap<Arc<str>, GridGlide>,
    /// Departing items currently fading out underneath surviving content.
    ghosts: Vec<DepartingGhost>,
}

/// Per-pane coordinator for Atlas-style file deletion animations.
#[derive(Default)]
pub(crate) struct DeleteMotion {
    state: RefCell<DeleteMotionState>,
}

impl DeleteMotion {
    /// Clears all retained positions, slides, and departing ghosts immediately.
    pub(crate) fn reset(&self) {
        let mut st = self.state.borrow_mut();
        st.drawn.clear();
        st.before = None;
        st.row_slides.clear();
        st.grid_glides.clear();
        st.ghosts.clear();
    }

    /// Called once per frame at the start of `render_list`, before visible items are built.
    pub(crate) fn begin_frame(&self, epoch: DeleteEpoch) {
        if !crate::motion::enabled() {
            self.reset();
            self.state.borrow_mut().epoch = epoch;
            return;
        }
        let mut st = self.state.borrow_mut();
        let context_changed = st.epoch.folder != epoch.folder
            || st.epoch.view_mode != epoch.view_mode
            || st.epoch.filter != epoch.filter;
        let scroll_or_size_changed = (st.epoch.scroll_y - epoch.scroll_y).abs() > 1
            || (st.epoch.width - epoch.width).abs() > 1
            || (st.epoch.height - epoch.height).abs() > 1;
        if context_changed {
            st.drawn.clear();
            st.before = None;
            st.row_slides.clear();
            st.grid_glides.clear();
            st.ghosts.clear();
        } else if scroll_or_size_changed {
            // Match Atlas: scrolling or resizing snaps running slides and clears stale ghosts so
            // rows never appear detached from the scrollbar.
            st.before = None;
            st.row_slides.clear();
            st.grid_glides.clear();
            st.ghosts.clear();
        }
        st.epoch = epoch;

        // `before` lives for exactly the single frame after items leave the listing.
        match &mut st.before {
            Some((_, seen)) if *seen => st.before = None,
            Some((_, seen)) => *seen = true,
            None => {}
        }
    }

    /// Called right before `removed` items are removed from the current folder's listing.
    /// Captures departing ghosts for any removed item currently visible on screen, and snapshots
    /// surviving items' painted coordinates for FLIP neighbor reflow.
    pub(crate) fn on_items_removed(&self, removed: Vec<RemovedItem>) {
        if !crate::motion::enabled() || removed.is_empty() {
            return;
        }
        let now = Instant::now();
        let mut st = self.state.borrow_mut();
        if st.drawn.is_empty() {
            return;
        }
        let mut removed_any_visible = false;
        let mut before: HashMap<Arc<str>, (f32, f32)> = HashMap::with_capacity(st.drawn.len());
        for (name, bounds) in &st.drawn {
            before.insert(
                Arc::clone(name),
                (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
            );
        }
        for item in removed {
            if let Some(bounds) = st.drawn.remove(&item.name) {
                removed_any_visible = true;
                st.row_slides.remove(&item.name);
                st.grid_glides.remove(&item.name);
                // Replace any previous ghost of the same name.
                st.ghosts.retain(|g| g.item.name != item.name);
                if st.ghosts.len() < MAX_GHOSTS {
                    st.ghosts.push(DepartingGhost {
                        item,
                        bounds,
                        opacity: Spring1D::new(1.0, 0.0, now),
                    });
                }
            }
        }
        if removed_any_visible {
            st.before = Some((before, false));
        }
    }

    /// Wraps a live Details/Columns row so it records its bounds and spring-slides smoothly when a
    /// preceding item is deleted.
    pub(crate) fn wrap_row(self: &Rc<Self>, key: Arc<str>, child: AnyElement) -> AnyElement {
        if !crate::motion::enabled() {
            return child;
        }
        DeleteFlipItem {
            key,
            is_grid: false,
            motion: Rc::clone(self),
            child,
        }
        .into_any_element()
    }

    /// Wraps a live Icons/Grid tile so it records its bounds and 2D-glides smoothly when a
    /// preceding tile is deleted.
    pub(crate) fn wrap_tile(self: &Rc<Self>, key: Arc<str>, child: AnyElement) -> AnyElement {
        if !crate::motion::enabled() {
            return child;
        }
        DeleteFlipItem {
            key,
            is_grid: true,
            motion: Rc::clone(self),
            child,
        }
        .into_any_element()
    }

    /// Renders the non-interactive departing ghosts layer (must be placed BEFORE the live list so
    /// surviving items slide cleanly over fading ghosts without ever losing clicks or hover).
    pub(crate) fn ghost_layer(self: &Rc<Self>) -> Option<AnyElement> {
        if !crate::motion::enabled() || self.state.borrow().ghosts.is_empty() {
            return None;
        }
        Some(
            DeleteGhostsElement {
                motion: Rc::clone(self),
            }
            .into_any_element(),
        )
    }

    /// Computes `(dx, dy, active)` for a live item laid out at `bounds`, updating `drawn` to its
    /// actual visual position so rapid consecutive deletes retarget cleanly mid-flight.
    fn place_live(&self, key: &Arc<str>, bounds: Bounds<Pixels>, is_grid: bool) -> (f32, f32, bool) {
        let now = Instant::now();
        let x = f32::from(bounds.origin.x);
        let y = f32::from(bounds.origin.y);
        let h = f32::from(bounds.size.height).max(1.0);
        let mut st = self.state.borrow_mut();

        if let Some((old_x, old_y)) = st.before.as_mut().and_then(|(map, _)| map.remove(key)) {
            let dx = old_x - x;
            let dy = old_y - y;
            if is_grid {
                if dx.abs() > 0.5 || dy.abs() > 0.5 {
                    st.grid_glides.insert(
                        Arc::clone(key),
                        GridGlide {
                            start_dx: dx,
                            start_dy: dy,
                            started_at: now,
                        },
                    );
                }
            } else if dy.abs() > 0.5 {
                // Clamp long off-screen jumps (matching Atlas's `long_journey_rows`) so nearby
                // survivors keep crisp true FLIP without sweeping wildly across the viewport.
                let max_jump = h * 12.0;
                let clamped_dy = dy.clamp(-max_jump, max_jump);
                let prev_vel = st.row_slides.get(key).map_or(0.0, |s| s.velocity);
                let mut spring = Spring1D::new(clamped_dy, 0.0, now);
                spring.velocity = prev_vel;
                st.row_slides.insert(Arc::clone(key), spring);
            }
        }

        let (dx, dy, active) = if is_grid {
            if let Some(glide) = st.grid_glides.get(key).copied() {
                let ((dx, dy), running) = glide.sample(now);
                if !running {
                    st.grid_glides.remove(key);
                }
                (dx, dy, running)
            } else {
                (0.0, 0.0, false)
            }
        } else if let Some(spring) = st.row_slides.get_mut(key) {
            let (dy, running) = spring.sample(0.0, PX_EPSILON, now);
            if !running {
                st.row_slides.remove(key);
            }
            (0.0, dy, running)
        } else {
            (0.0, 0.0, false)
        };

        st.drawn.insert(
            Arc::clone(key),
            Bounds {
                origin: point(px(x + dx), px(y + dy)),
                size: bounds.size,
            },
        );
        (dx, dy, active)
    }

    /// Samples all departing ghosts at `now`, dropping settled ones and returning the active ones
    /// with their current opacity.
    fn sample_ghosts(&self, now: Instant) -> Vec<(RemovedItem, Bounds<Pixels>, f32)> {
        let mut st = self.state.borrow_mut();
        let mut out = Vec::with_capacity(st.ghosts.len());
        st.ghosts.retain_mut(|ghost| {
            let (opacity, running) = ghost.opacity.sample(0.0, UNIT_EPSILON, now);
            if running && opacity > UNIT_EPSILON {
                out.push((
                    ghost.item.clone(),
                    ghost.bounds,
                    opacity.clamp(0.0, 1.0),
                ));
                true
            } else {
                false
            }
        });
        out
    }
}

/// Live item wrapper (Details row or Grid tile) providing FLIP spring/glide offsets.
struct DeleteFlipItem {
    key: Arc<str>,
    is_grid: bool,
    motion: Rc<DeleteMotion>,
    child: AnyElement,
}

impl Element for DeleteFlipItem {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let (dx, dy, active) = self.motion.place_live(&self.key, bounds, self.is_grid);
        if active {
            window.request_animation_frame();
        }
        window.with_element_offset(point(px(dx), px(dy)), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// Non-interactive layer painting fading departing ghosts at their pre-delete positions.
struct DeleteGhostsElement {
    motion: Rc<DeleteMotion>,
}

struct PreparedGhost {
    element: AnyElement,
}

impl Element for DeleteGhostsElement {
    type RequestLayoutState = ();
    type PrepaintState = Vec<PreparedGhost>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.position = gpui::Position::Absolute;
        style.inset = gpui::Edges::all(px(0.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let ghosts = self.motion.sample_ghosts(Instant::now());
        if !ghosts.is_empty() {
            window.request_animation_frame();
        }
        let mut prepared = Vec::with_capacity(ghosts.len());
        for (item, ghost_bounds, opacity) in ghosts {
            let mut el = build_ghost_element(&item, ghost_bounds, opacity);
            let avail = size(
                gpui::AvailableSpace::Definite(ghost_bounds.size.width),
                gpui::AvailableSpace::Definite(ghost_bounds.size.height),
            );
            el.layout_as_root(avail, window, cx);
            // Position exactly where the deleted item stood, with a subtle 3 px dissolve lift so
            // the fade reads effortlessly even beside identical neighbors.
            let lift = px((1.0 - opacity) * -3.0);
            let origin = point(ghost_bounds.origin.x, ghost_bounds.origin.y + lift);
            el.prepaint_at(origin, window, cx);
            prepared.push(PreparedGhost { element: el });
        }
        let _ = bounds;
        prepared
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if prepaint.is_empty() {
            return;
        }
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for ghost in prepaint {
                ghost.element.paint(window, cx);
            }
        });
    }
}

/// Builds a pure-paint replica of a departing row or grid tile using Arke's theme tokens.
fn build_ghost_element(item: &RemovedItem, bounds: Bounds<Pixels>, opacity: f32) -> AnyElement {
    let text_color = if item.entry.is_hidden() {
        theme::text_subtle()
    } else {
        theme::text()
    };
    if item.is_grid {
        div()
            .opacity(opacity)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .flex()
            .flex_col()
            .items_center()
            .pt(theme::s_4())
            .px(theme::s_4())
            .gap(theme::s_4())
            .rounded(theme::r_8())
            .text_color(text_color)
            .child(
                div()
                    .size(item.tile_image)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(entry_visual(
                        &item.entry,
                        item.image.clone(),
                        item.tile_image,
                        item.tile_icon,
                        item.ui_scale,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .text_center()
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_size(theme::fs_12())
                    .child(item.shown_name.clone()),
            )
            .into_any_element()
    } else {
        div()
            .opacity(opacity)
            .w(bounds.size.width)
            .h(bounds.size.height)
            .flex()
            .items_center()
            .pl(layout::row_pad_l())
            .pr(layout::row_pad_r())
            .gap(layout::col_gap())
            .text_color(text_color)
            .child(entry_visual(
                &item.entry,
                item.image.clone(),
                theme::icon(),
                theme::icon(),
                item.ui_scale,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(item.shown_name.clone()),
            )
            .into_any_element()
    }
}

// ───────────────────────── Sidebar Recycle Bin Pulse ─────────────────────────

static RECYCLE_PULSE: Mutex<Option<Instant>> = Mutex::new(None);

/// Triggers Atlas's `140 ms` Recycle Bin acknowledgement pulse in the sidebar.
pub(crate) fn trigger_recycle_pulse() {
    if !crate::motion::enabled() {
        return;
    }
    *RECYCLE_PULSE.lock() = Some(Instant::now());
}

/// Samples the Recycle Bin pulse strength in `[0.0, 0.65]` at `now`; `None` once finished.
pub(crate) fn recycle_pulse_alpha(now: Instant) -> Option<f32> {
    if !crate::motion::enabled() {
        return None;
    }
    let started = (*RECYCLE_PULSE.lock())?;
    let elapsed = now.saturating_duration_since(started).as_secs_f32();
    if elapsed >= RECYCLE_PULSE_SECS {
        *RECYCLE_PULSE.lock() = None;
        return None;
    }
    let t = elapsed / RECYCLE_PULSE_SECS;
    Some((1.0 - ease_out_quart(t)) * RECYCLE_PULSE_PEAK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn test_bounds(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        }
    }

    fn fake_entry(name: &str) -> Entry {
        Entry::new(name, arke_core::EntryKind::File, 128, None, 0)
    }

    fn removed_item(name: &str, is_grid: bool) -> RemovedItem {
        RemovedItem {
            name: Arc::from(name),
            shown_name: SharedString::from(name.to_owned()),
            entry: fake_entry(name),
            image: None,
            is_grid,
            tile_image: px(64.),
            tile_icon: px(48.),
            ui_scale: 1.0,
        }
    }

    #[test]
    fn critically_damped_spring_fades_monotonically_without_overshoot() {
        let t0 = Instant::now();
        let mut s = Spring1D::new(1.0, 0.0, t0);
        let mut prev = 1.0_f32;
        for frame in 1..=20 {
            let (val, active) = s.sample(0.0, UNIT_EPSILON, t0 + Duration::from_millis(frame * 16));
            assert!(val <= prev + 1e-5, "must decay monotonically: {val} > {prev}");
            assert!(val >= 0.0, "must never overshoot below 0: {val}");
            prev = val;
            if !active {
                break;
            }
        }
        let (final_val, active) = s.sample(0.0, UNIT_EPSILON, t0 + Duration::from_millis(600));
        assert!(!active);
        assert_eq!(final_val, 0.0);
    }

    #[test]
    fn deleting_row_creates_fading_ghost_and_slides_surviving_neighbors_upward() {
        crate::motion::force_for_test(true);
        let motion = DeleteMotion::default();
        let epoch = DeleteEpoch {
            folder: Some(PathBuf::from(r"C:\test")),
            view_mode: ViewMode::Details,
            filter: String::new(),
            scroll_y: 0,
            width: 800,
            height: 600,
        };
        motion.begin_frame(epoch.clone());
        let a: Arc<str> = Arc::from("a.txt");
        let b: Arc<str> = Arc::from("b.txt");
        let c: Arc<str> = Arc::from("c.txt");
        assert_eq!(motion.place_live(&a, test_bounds(0., 0., 400., 28.), false).2, false);
        assert_eq!(motion.place_live(&b, test_bounds(0., 28., 400., 28.), false).2, false);
        assert_eq!(motion.place_live(&c, test_bounds(0., 56., 400., 28.), false).2, false);

        // Delete `a.txt`; `b.txt` and `c.txt` move up by 28 px.
        motion.on_items_removed(vec![removed_item("a.txt", false)]);
        motion.begin_frame(epoch);

        let ghosts = motion.sample_ghosts(Instant::now() + Duration::from_millis(32));
        assert_eq!(ghosts.len(), 1);
        assert_eq!(&*ghosts[0].0.name, "a.txt");
        assert!(ghosts[0].2 > 0.0 && ghosts[0].2 < 1.0);

        let (dx, dy, active) = motion.place_live(&b, test_bounds(0., 0., 400., 28.), false);
        assert_eq!(dx, 0.0);
        assert!(active, "surviving row b.txt must spring-slide from y=28 to y=0");
        assert!(dy > 20.0 && dy <= 28.0, "expected starting offset near +28, got {dy}");

        crate::motion::force_for_test(false);
    }

    #[test]
    fn folder_change_and_scroll_snap_immediately() {
        crate::motion::force_for_test(true);
        let motion = DeleteMotion::default();
        let epoch = DeleteEpoch {
            folder: Some(PathBuf::from(r"C:\a")),
            view_mode: ViewMode::Icons,
            filter: String::new(),
            scroll_y: 0,
            width: 800,
            height: 600,
        };
        motion.begin_frame(epoch.clone());
        let a: Arc<str> = Arc::from("a.png");
        let b: Arc<str> = Arc::from("b.png");
        motion.place_live(&a, test_bounds(0., 0., 100., 110.), true);
        motion.place_live(&b, test_bounds(100., 0., 100., 110.), true);

        motion.on_items_removed(vec![removed_item("a.png", true)]);
        // Scrolling resets ghosts and snaps tiles cleanly.
        let scrolled = DeleteEpoch {
            scroll_y: 40,
            ..epoch
        };
        motion.begin_frame(scrolled);
        assert!(motion.sample_ghosts(Instant::now()).is_empty());
        let (dx, dy, active) = motion.place_live(&b, test_bounds(0., 0., 100., 110.), true);
        assert!(!active && dx == 0.0 && dy == 0.0);

        crate::motion::force_for_test(false);
    }

    #[test]
    fn recycle_pulse_decays_over_140ms() {
        crate::motion::force_for_test(true);
        trigger_recycle_pulse();
        let now = Instant::now();
        let start = recycle_pulse_alpha(now + Duration::from_millis(5)).unwrap_or(0.0);
        let mid = recycle_pulse_alpha(now + Duration::from_millis(70)).unwrap_or(0.0);
        let end = recycle_pulse_alpha(now + Duration::from_millis(200));
        assert!(start > mid && mid > 0.0, "start={start}, mid={mid}");
        assert!(end.is_none(), "pulse must finish after 140 ms");
        crate::motion::force_for_test(false);
    }
}
