//! Where everything goes. Plain data with no UI types, in pixels of the work area under the top bar.

use std::collections::BTreeMap;

/// The height of a panel's header, all that shows of a collapsed one.
pub const HEADER: f32 = 36.0;
/// The space between panels, and between a panel and the edge.
const GAP: f32 = 16.0;
/// The columns kept for panels on each side. The photo stays between them, whatever the panels do.
pub const LEFT_COLUMN: f32 = 292.0;
pub const RIGHT_COLUMN: f32 = 340.0;
/// The space between the pieces stacked under the photo.
pub const EDGE: f32 = 12.0;
/// The strip along the bottom that holds the presets button.
pub const PRESETS_BAR: f32 = 44.0;
/// The height of the open presets tray.
pub const TRAY: f32 = 132.0;
/// The height kept under the photo for the toolbar.
const TOOLBAR_ROW: f32 = 44.0;
/// The least a docked inspector keeps when it shares its side with panels at home.
const INSPECTOR_MIN: f32 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PanelId {
    Masks,
    Loupe,
    Inspector,
    Blank(usize),
}

impl PanelId {
    pub const BUILT_INS: [Self; 3] = [Self::Masks, Self::Loupe, Self::Inspector];

    pub fn key(self) -> String {
        match self {
            Self::Masks => "masks".into(),
            Self::Loupe => "loupe".into(),
            Self::Inspector => "inspector".into(),
            Self::Blank(n) => format!("blank-{n}"),
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::Masks => "Masks".into(),
            Self::Loupe => "Loupe & Zones".into(),
            Self::Inspector => "Inspector".into(),
            Self::Blank(n) => format!("Panel {n}"),
        }
    }

    pub fn width(self) -> f32 {
        match self {
            Self::Masks | Self::Loupe | Self::Blank(_) => 260.0,
            Self::Inspector => 308.0,
        }
    }

    /// The column the panel starts in.
    fn home_side(self) -> Option<Side> {
        match self {
            Self::Masks | Self::Loupe => Some(Side::Left),
            Self::Inspector => Some(Side::Right),
            Self::Blank(_) => None,
        }
    }

    /// The height outside a dock. The inspector docked takes what its side has left.
    fn height(self) -> f32 {
        match self {
            Self::Masks | Self::Blank(_) => 240.0,
            Self::Loupe => 300.0,
            Self::Inspector => 560.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Place {
    /// Floating where the layout starts it.
    #[default]
    Home,
    /// Floating where it was put, as tall as it was when picked up.
    Float {
        at: Anchor,
        height: f32,
    },
    Docked(Side),
}

/// Where a box was put, measured from the edges it was nearest, so that it keeps to them when the
/// area changes size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Each axis: the gap to the near edge, and whether that is the far one (right or bottom).
    x: (f32, bool),
    y: (f32, bool),
}

impl Anchor {
    fn new([x, y]: [f32; 2], [width, height]: [f32; 2], area: [f32; 2]) -> Self {
        let axis = |at: f32, size: f32, room: f32| {
            let far = at + size / 2.0 > room / 2.0;
            (if far { room - size - at } else { at }, far)
        };
        Self { x: axis(x, width, area[0]), y: axis(y, height, area[1]) }
    }

    /// The box's corner in an area of this size. It may lie outside, so clamp it.
    fn resolve(self, [width, height]: [f32; 2], area: [f32; 2]) -> [f32; 2] {
        let axis = |(gap, far): (f32, bool), size: f32, room: f32| if far { room - size - gap } else { gap };
        [axis(self.x, width, area[0]), axis(self.y, height, area[1])]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Panel {
    pub place: Place,
    pub pinned: bool,
    pub collapsed: bool,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Room to leave below a fitted photo for the toolbar and presets.
pub const FIT_BOTTOM: f32 = PRESETS_BAR + TOOLBAR_ROW + EDGE / 2.0;

/// Initial framing only. The image layer covers the entire work area.
pub fn fit_rect([width, height]: [f32; 2]) -> Rect {
    Rect {
        x: LEFT_COLUMN,
        y: 0.0,
        width: (width - LEFT_COLUMN - RIGHT_COLUMN).max(0.0),
        height: (height - FIT_BOTTOM).max(0.0),
    }
}

/// Where the toolbar starts: centered just under the photo as it is fitted into `area`, whatever it
/// has since been panned or zoomed to. With no photo, at the foot of the area.
pub fn toolbar_home(area: Rect, image: Option<[u32; 2]>, toolbar_width: f32) -> [f32; 2] {
    let bottom = image.map_or(area.height, |[width, height]| {
        let zoom = (area.width / width as f32).min(area.height / height as f32);
        (area.height + height as f32 * zoom) / 2.0
    });
    [area.x + (area.width - toolbar_width) / 2.0, area.y + bottom + EDGE / 2.0]
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    panels: BTreeMap<PanelId, Panel>,
    /// Back to front.
    order: Vec<PanelId>,
    /// Where the toolbar was put; unset, it follows the photo.
    toolbar: Option<Anchor>,
}

impl Default for Layout {
    fn default() -> Self {
        let panels = PanelId::BUILT_INS.map(|id| (id, Panel::default())).into();
        Self { panels, order: PanelId::BUILT_INS.to_vec(), toolbar: None }
    }
}

impl Layout {
    pub fn ids(&self) -> impl Iterator<Item = PanelId> + '_ {
        self.panels.keys().copied()
    }

    pub fn add_blank_panel(&mut self, area: [f32; 2]) -> PanelId {
        let number = self.panels.len() - PanelId::BUILT_INS.len() + 1;
        let id = PanelId::Blank(number);
        self.panels.insert(id, Panel::default());
        self.order.push(id);
        self.reset(id, area);
        id
    }

    pub fn panel(&self, id: PanelId) -> Panel {
        self.panels[&id]
    }

    fn panel_mut(&mut self, id: PanelId) -> &mut Panel {
        self.panels.get_mut(&id).unwrap()
    }

    /// Move `id` unless it is pinned.
    fn place(&mut self, id: PanelId, place: Place) {
        if !self.panel(id).pinned {
            self.panel_mut(id).place = place;
        }
    }

    pub fn dock(&mut self, id: PanelId, side: Side) {
        self.place(id, Place::Docked(side));
    }

    pub fn reset(&mut self, id: PanelId, area: [f32; 2]) {
        if let PanelId::Blank(number) = id {
            let offset = ((number - 1) % 7) as f32 * 32.0;
            let x = (area[0] - id.width()) / 2.0 + offset;
            let y = ((area[1] - id.height()) / 3.0 + offset).min((area[1] - id.height() - GAP).max(0.0));
            let at = Anchor::new(clamp(id, [x, y], area), [id.width(), HEADER], area);
            self.place(id, Place::Float { at, height: id.height() });
        } else {
            self.place(id, Place::Home);
        }
    }

    /// Lift `id` off where it is, just clear of it, so that the change shows.
    pub fn float(&mut self, id: PanelId, area: [f32; 2]) {
        if !matches!(self.panel(id).place, Place::Float { .. }) {
            self.nudge(id, [24.0, 24.0], area);
        }
    }

    /// Where `id` shows in an area of this size; `None` when it is closed.
    pub fn rect(&self, id: PanelId, area: [f32; 2]) -> Option<Rect> {
        self.arrange(area).into_iter().find(|(panel, _)| *panel == id).map(|(_, rect)| rect)
    }

    /// Move `id` by `delta` from where it shows now, keeping it inside the area.
    pub fn nudge(&mut self, id: PanelId, delta: [f32; 2], area: [f32; 2]) {
        let Some(rect) = self.rect(id, area) else {
            return;
        };
        self.move_to(id, [rect.x + delta[0], rect.y + delta[1]], area);
    }

    /// Float `id` with its corner at `position`, or as near as the area allows.
    pub fn move_to(&mut self, id: PanelId, position: [f32; 2], area: [f32; 2]) {
        let [x, y] = clamp(id, position, area);
        // Moving a panel doesn't resize it.
        let height = match self.panel(id).place {
            Place::Float { height, .. } => height,
            Place::Home if !self.panel(id).collapsed => self.rect(id, area).map_or(id.height(), |rect| rect.height),
            _ => id.height(),
        };
        let at = Anchor::new([x, y], [id.width(), HEADER], area);
        self.place(id, Place::Float { at, height });
        self.raise(id);
    }

    /// The toolbar's corner: where it was put, or `home`, kept inside the area either way.
    pub fn toolbar(&self, home: [f32; 2], size: [f32; 2], area: [f32; 2]) -> [f32; 2] {
        inside_area(self.toolbar.map_or(home, |at| at.resolve(size, area)), size, area)
    }

    pub fn move_toolbar(&mut self, position: [f32; 2], size: [f32; 2], area: [f32; 2]) {
        // Stored clamped, so dragging back from past an edge responds at once.
        self.toolbar = Some(Anchor::new(inside_area(position, size, area), size, area));
    }

    pub fn raise(&mut self, id: PanelId) {
        if let Some(from) = self.order.iter().position(|&panel| panel == id) {
            self.order[from..].rotate_left(1);
        }
    }

    pub fn toggle_pinned(&mut self, id: PanelId) {
        self.panel_mut(id).pinned ^= true;
    }

    pub fn all_pinned(&self) -> bool {
        self.panels.values().all(|panel| panel.pinned)
    }

    pub fn pin_all(&mut self, pinned: bool) {
        for panel in self.panels.values_mut() {
            panel.pinned = pinned;
        }
    }

    pub fn toggle_collapsed(&mut self, id: PanelId) {
        self.panel_mut(id).collapsed ^= true;
    }

    pub fn set_hidden(&mut self, id: PanelId, hidden: bool) {
        self.panel_mut(id).hidden = hidden;
        if !hidden {
            self.raise(id);
        }
    }

    /// The visible panels' rectangles in an area of this size, back to front. Positions are clamped
    /// here, so a shrinking window can't leave a panel out of reach.
    pub fn arrange(&self, area: [f32; 2]) -> Vec<(PanelId, Rect)> {
        let [width, height] = area;
        let mut panels = Vec::new();
        // The bottom of what is docked on each side.
        let mut docked_to = [0.0_f32; 2];

        for side in [Side::Left, Side::Right] {
            let docked: Vec<PanelId> = self
                .ids()
                .filter(|&id| !self.panel(id).hidden && self.panel(id).place == Place::Docked(side))
                .collect();
            // What the panels at home on this side need below the dock.
            let reserved: f32 = self.at_home(side).map(|id| self.height_at_home(id) + GAP).sum();
            let column = if side == Side::Left { LEFT_COLUMN } else { RIGHT_COLUMN };
            let mut top = 0.0;
            for (position, &id) in docked.iter().enumerate() {
                // Leave each panel below at least its header.
                let below = (docked.len() - position - 1) as f32 * HEADER;
                let available = (height - top - below).max(HEADER);
                let wanted = match id {
                    _ if self.panel(id).collapsed => HEADER,
                    PanelId::Inspector => (available - reserved).max(INSPECTOR_MIN),
                    _ => id.height(),
                };
                let wide = id.width().min(column);
                let x = if side == Side::Left { 0.0 } else { width - wide };
                let rect = Rect { x, y: top, width: wide, height: wanted.min(available) };
                top += rect.height;
                panels.push((id, rect));
            }
            docked_to[side as usize] = top;
        }

        // Panels at home keep to their column, below whatever is docked there.
        let mut home = BTreeMap::new();
        for side in [Side::Left, Side::Right] {
            let docked = docked_to[side as usize];
            let mut free = if docked > 0.0 { docked + GAP } else { GAP };
            for id in self.at_home(side) {
                let x = if side == Side::Left {
                    GAP
                } else {
                    width - id.width() - GAP
                };
                let start = if id == PanelId::Loupe {
                    GAP + PanelId::Masks.height() + GAP
                } else {
                    GAP
                };
                let y = free.max(start);
                free = y + self.height_at_home(id) + GAP;
                home.insert(id, [x, y]);
            }
        }

        for &id in &self.order {
            let panel = self.panel(id);
            if panel.hidden || matches!(panel.place, Place::Docked(_)) {
                continue;
            }
            let wanted = match panel.place {
                Place::Float { at, .. } => at.resolve([id.width(), HEADER], area),
                _ => home[&id],
            };
            let [x, y] = clamp(id, wanted, area);
            let tall = if panel.collapsed {
                HEADER
            } else if let Place::Float { height, .. } = panel.place {
                height
            } else if id == PanelId::Inspector {
                (height - y - GAP).max(HEADER)
            } else {
                id.height().min((height - y).max(HEADER))
            };
            panels.push((id, Rect { x, y, width: id.width(), height: tall }));
        }

        panels
    }

    /// The panels showing at their starting places on `side`, top first.
    fn at_home(&self, side: Side) -> impl Iterator<Item = PanelId> {
        PanelId::BUILT_INS.into_iter().filter(move |&id| {
            let panel = self.panel(id);
            id.home_side() == Some(side) && !panel.hidden && panel.place == Place::Home
        })
    }

    fn height_at_home(&self, id: PanelId) -> f32 {
        if self.panel(id).collapsed { HEADER } else { id.height() }
    }
}

/// Keep the whole width and at least the header of a panel inside the area.
fn clamp(id: PanelId, position: [f32; 2], area: [f32; 2]) -> [f32; 2] {
    inside_area(position, [id.width(), HEADER], area)
}

/// The nearest corner to `position` that keeps a box of this size inside the area.
fn inside_area([x, y]: [f32; 2], [width, height]: [f32; 2], area: [f32; 2]) -> [f32; 2] {
    [x.clamp(0.0, (area[0] - width).max(0.0)), y.clamp(0.0, (area[1] - height).max(0.0))]
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: [f32; 2] = [1400.0, 850.0];

    fn rect(layout: &Layout, id: PanelId) -> Rect {
        layout.rect(id, AREA).unwrap()
    }

    fn inside(layout: &Layout, area: [f32; 2]) {
        for (id, rect) in layout.arrange(area) {
            assert!(rect.x >= 0.0 && rect.x + rect.width <= area[0], "{id:?} {rect:?}");
            assert!(rect.y >= 0.0 && rect.y + HEADER <= area[1], "{id:?} {rect:?}");
        }
    }

    #[test]
    fn the_starting_panels_fit_their_columns() {
        let layout = Layout::default();
        let [masks, inspector] = [PanelId::Masks, PanelId::Inspector].map(|id| rect(&layout, id));
        assert!(masks.x + masks.width <= LEFT_COLUMN && inspector.x >= AREA[0] - RIGHT_COLUMN);
        assert_eq!((masks.x, inspector.height), (16.0, 818.0));
    }

    #[test]
    fn docked_panels_stack_and_the_inspector_takes_the_rest() {
        let mut layout = Layout::default();
        for id in PanelId::BUILT_INS {
            layout.dock(id, Side::Left);
        }
        let [masks, loupe, inspector] = PanelId::BUILT_INS.map(|id| rect(&layout, id));
        assert_eq!((masks.y, loupe.y, inspector.y), (0.0, 240.0, 540.0));
        assert_eq!(inspector.height, 310.0);
        inside(&layout, [1400.0, 300.0]);
    }

    #[test]
    fn a_pinned_panel_stays_put() {
        let mut layout = Layout::default();
        layout.toggle_pinned(PanelId::Masks);
        layout.dock(PanelId::Masks, Side::Right);
        layout.nudge(PanelId::Masks, [50.0, 50.0], AREA);
        layout.float(PanelId::Masks, AREA);
        assert_eq!(layout.panel(PanelId::Masks).place, Place::Home);
        layout.toggle_pinned(PanelId::Masks);
        layout.dock(PanelId::Masks, Side::Right);
        assert_eq!(layout.panel(PanelId::Masks).place, Place::Docked(Side::Right));
    }

    #[test]
    fn a_moved_panel_is_clamped_and_follows_a_shrinking_window() {
        let mut layout = Layout::default();
        layout.nudge(PanelId::Loupe, [5000.0, 5000.0], AREA);
        inside(&layout, AREA);
        inside(&layout, [600.0, 300.0]);
        // Growing again restores where it was put.
        assert_eq!(rect(&layout, PanelId::Loupe).x, 1140.0);
    }

    #[test]
    fn a_moved_panel_keeps_its_size() {
        let mut layout = Layout::default();
        layout.move_to(PanelId::Inspector, [500.0, 200.0], AREA);
        let moved = rect(&layout, PanelId::Inspector);
        assert_eq!((moved.x, moved.y, moved.height), (500.0, 200.0, 818.0));
    }

    #[test]
    fn the_toolbar_follows_its_home_until_moved_and_stays_inside() {
        let mut layout = Layout::default();
        let size = [200.0, 34.0];
        assert_eq!(layout.toolbar([500.0, 600.0], size, AREA), [500.0, 600.0]);
        layout.move_toolbar([40.0, 50.0], size, AREA);
        assert_eq!(layout.toolbar([500.0, 600.0], size, AREA), [40.0, 50.0]);
        layout.move_toolbar([5000.0, 5000.0], size, AREA);
        assert_eq!(layout.toolbar([500.0, 600.0], size, AREA), [1200.0, 816.0]);
    }

    #[test]
    fn closing_collapsing_and_raising() {
        let mut layout = Layout::default();
        layout.set_hidden(PanelId::Masks, true);
        layout.set_hidden(PanelId::Loupe, true);
        layout.set_hidden(PanelId::Masks, false);
        assert_eq!(layout.arrange(AREA).last().unwrap().0, PanelId::Masks);
        layout.toggle_collapsed(PanelId::Masks);
        assert_eq!(rect(&layout, PanelId::Masks).height, HEADER);
    }

    #[test]
    fn a_moved_panel_and_toolbar_keep_to_their_edges_when_the_window_grows() {
        let wide = [2400.0, 1250.0];
        let mut layout = Layout::default();
        layout.move_to(PanelId::Inspector, [1080.0, 16.0], AREA);
        layout.move_to(PanelId::Masks, [20.0, 30.0], AREA);
        layout.move_toolbar([600.0, 800.0], [220.0, 40.0], AREA);

        let inspector = layout.rect(PanelId::Inspector, wide).unwrap();
        assert_eq!((inspector.x, inspector.y), (2080.0, 16.0), "as far from the right edge as before");
        let masks = layout.rect(PanelId::Masks, wide).unwrap();
        assert_eq!((masks.x, masks.y), (20.0, 30.0));
        assert_eq!(layout.toolbar([0.0, 0.0], [220.0, 40.0], wide)[1], 1200.0, "as far from the bottom");
        // Back at the first size, everything is where it was put.
        assert_eq!(rect(&layout, PanelId::Inspector).x, 1080.0);
        assert_eq!(layout.toolbar([0.0, 0.0], [220.0, 40.0], AREA), [600.0, 800.0]);
    }

    #[test]
    fn docking_leaves_the_photo_clear_and_the_panels_apart() {
        let clear_of_the_photo = |layout: &Layout| {
            let panels = layout.arrange(AREA);
            for (id, rect) in &panels {
                let left = rect.x + rect.width <= LEFT_COLUMN;
                assert!(left || rect.x >= AREA[0] - RIGHT_COLUMN, "{id:?} {rect:?}");
            }
            for (index, (first, a)) in panels.iter().enumerate() {
                for (second, b) in &panels[index + 1..] {
                    let apart =
                        a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height <= b.y || b.y + b.height <= a.y;
                    assert!(apart, "{first:?} {a:?} covers {second:?} {b:?}");
                }
            }
        };
        for id in PanelId::BUILT_INS {
            for side in [Side::Left, Side::Right] {
                let mut layout = Layout::default();
                layout.dock(id, side);
                clear_of_the_photo(&layout);
            }
        }
    }
}
