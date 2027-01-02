//! Where everything goes. Plain data with no UI types, in pixels of the work area under the top bar.

use std::collections::BTreeMap;

/// Height of the application bar above the work area.
pub const TOP_BAR: f32 = 48.0;
/// The height of a panel's header, all that shows of a collapsed one.
pub const HEADER: f32 = 36.0;
/// The space between panels, and between a panel and the edge.
pub const GAP: f32 = 16.0;
/// Side hosts and initial fit margins.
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
/// Minimum height of the Adjustments panel before a stack starts scrolling.
const ADJUSTMENTS_MIN: f32 = HEADER + 2. + 24. + 2. * 28. + 8. + 11. * 25.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PanelId {
    Masks,
    Loupe,
    Filters,
    Presets,
    History,
    OriginalImage,
    Histogram,
    ZoneSystem,
    Sensitivity,
    Levels,
    Adjustments,
    Blank(usize),
}

impl PanelId {
    pub const BUILT_INS: [Self; 11] = [
        Self::Masks,
        Self::Loupe,
        Self::Filters,
        Self::Presets,
        Self::History,
        Self::OriginalImage,
        Self::Histogram,
        Self::ZoneSystem,
        Self::Sensitivity,
        Self::Levels,
        Self::Adjustments,
    ];
    const STARTING: [Self; 6] =
        [Self::Masks, Self::OriginalImage, Self::Histogram, Self::ZoneSystem, Self::Levels, Self::Adjustments];

    pub fn key(self) -> String {
        match self {
            Self::Masks => "masks".into(),
            Self::Loupe => "loupe".into(),
            Self::Filters => "filters".into(),
            Self::Presets => "presets".into(),
            Self::History => "history".into(),
            Self::OriginalImage => "original-image".into(),
            Self::Histogram => "histogram".into(),
            Self::ZoneSystem => "zone-system".into(),
            Self::Sensitivity => "sensitivity".into(),
            Self::Levels => "levels".into(),
            Self::Adjustments => "adjustments".into(),
            Self::Blank(n) => format!("blank-{n}"),
        }
    }

    pub fn title(self) -> String {
        match self {
            Self::Masks => "Masks".into(),
            Self::Loupe => "Loupe".into(),
            Self::Filters => "Filters".into(),
            Self::Presets => "Presets".into(),
            Self::History => "History".into(),
            Self::OriginalImage => "Original Image".into(),
            Self::Histogram => "Histogram".into(),
            Self::ZoneSystem => "Zone System".into(),
            Self::Sensitivity => "Sensitivity".into(),
            Self::Levels => "Levels".into(),
            Self::Adjustments => "Adjustments".into(),
            Self::Blank(n) => format!("Panel {n}"),
        }
    }

    pub fn width(self) -> f32 {
        match self.home_side() {
            Some(Side::Right) => RIGHT_COLUMN - 2.0 * GAP,
            _ => LEFT_COLUMN - 2.0 * GAP,
        }
    }

    /// The column the panel starts in.
    fn home_side(self) -> Option<Side> {
        match self {
            Self::Masks
            | Self::Loupe
            | Self::Presets
            | Self::History
            | Self::OriginalImage
            | Self::Histogram
            | Self::ZoneSystem => Some(Side::Left),
            Self::Filters | Self::Sensitivity | Self::Levels | Self::Adjustments => Some(Side::Right),
            Self::Blank(_) => None,
        }
    }

    fn blank_position(self, number: usize, area: [f32; 2]) -> Place {
        let offset = ((number - 1) % 7) as f32 * 32.0;
        let x = (area[0] - self.width()) / 2.0 + offset;
        let y = ((area[1] - self.height()) / 3.0 + offset).min((area[1] - self.height() - GAP).max(0.0));
        let at = Anchor::new(clamp(self.width(), [x, y], area), [self.width(), HEADER], area);
        Place::Float { at, width: self.width(), height: self.height() }
    }

    /// The height outside a dock. When docked, Adjustments fills the remaining space.
    fn height(self) -> f32 {
        match self {
            Self::Masks => 306.,
            Self::Filters | Self::Presets | Self::History | Self::OriginalImage | Self::Blank(_) => 240.0,
            Self::Histogram | Self::Sensitivity => 160.0,
            Self::ZoneSystem => 252.0,
            Self::Loupe => 300.0,
            Self::Levels => 356.0,
            Self::Adjustments => 560.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// Floating where it was put, at the size it had when picked up.
    Float {
        at: Anchor,
        width: f32,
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panel {
    pub place: Place,
    pub pinned: bool,
    pub collapsed: bool,
    pub hidden: bool,
}

impl Panel {
    fn new(place: Place) -> Self {
        Self { place, pinned: false, collapsed: false, hidden: false }
    }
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

/// Balance the outer margins in window coordinates. The work area already excludes the top bar.
pub const FIT_TOP: f32 = FIT_BOTTOM - TOP_BAR;
pub const FIT_SIDE: f32 = if LEFT_COLUMN > RIGHT_COLUMN {
    LEFT_COLUMN
} else {
    RIGHT_COLUMN
};

/// Initial framing only. The image layer covers the entire work area.
pub fn fit_rect([width, height]: [f32; 2]) -> Rect {
    Rect {
        x: FIT_SIDE,
        y: FIT_TOP,
        width: (width - 2.0 * FIT_SIDE).max(0.0),
        height: (height - FIT_TOP - FIT_BOTTOM).max(0.0),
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
    /// Filter by side for stack order or by floating placement for back-to-front order.
    order: Vec<PanelId>,
    /// Where the toolbar was put; unset, it follows the photo.
    toolbar: Option<Anchor>,
}

impl Default for Layout {
    fn default() -> Self {
        let panels = PanelId::BUILT_INS
            .map(|id| {
                let mut panel = Panel::new(Place::Docked(id.home_side().unwrap()));
                panel.hidden = !PanelId::STARTING.contains(&id);
                (id, panel)
            })
            .into();
        Self { panels, order: PanelId::BUILT_INS.to_vec(), toolbar: None }
    }
}

impl Layout {
    #[cfg(test)]
    pub fn with_masks_and_loupe() -> Self {
        let mut layout = Self::default();
        for id in PanelId::BUILT_INS {
            layout.set_hidden(id, !matches!(id, PanelId::Masks | PanelId::Loupe | PanelId::Adjustments));
        }
        layout
    }

    pub fn ids(&self) -> impl Iterator<Item = PanelId> + '_ {
        self.panels.keys().copied()
    }

    pub fn add_blank_panel(&mut self, area: [f32; 2]) -> PanelId {
        let number = self.panels.len() - PanelId::BUILT_INS.len() + 1;
        let id = PanelId::Blank(number);
        self.panels.insert(id, Panel::new(id.blank_position(number, area)));
        self.order.push(id);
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
        if self.panel(id).place != Place::Docked(side) {
            self.insert(id, side, None);
        }
    }

    pub fn insert(&mut self, id: PanelId, side: Side, before: Option<PanelId>) {
        if self.panel(id).pinned || before == Some(id) {
            return;
        }
        // Ignore drops in either gap adjacent to the source, including a last-row append.
        if self.panel(id).place == Place::Docked(side)
            && self.members(Some(side)).skip_while(|key| *key != id).nth(1) == before
        {
            return;
        }
        self.order.retain(|key| *key != id);
        let index =
            before.and_then(|key| self.order.iter().position(|other| *other == key)).unwrap_or(self.order.len());
        self.order.insert(index, id);
        self.place(id, Place::Docked(side));
    }

    pub fn members(&self, side: Option<Side>) -> impl Iterator<Item = PanelId> + '_ {
        self.order.iter().copied().filter(move |&id| {
            let panel = self.panel(id);
            !panel.hidden
                && match panel.place {
                    Place::Docked(host) => Some(host) == side,
                    Place::Float { .. } => side.is_none(),
                }
        })
    }

    pub fn reset(&mut self, id: PanelId, area: [f32; 2]) {
        if let PanelId::Blank(number) = id {
            self.place(id, id.blank_position(number, area));
        } else {
            let side = id.home_side().unwrap();
            let before = self.members(Some(side)).find(|&key| key > id);
            self.insert(id, side, before);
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
        let panel = self.panel(id);
        let (width, height) = match panel.place {
            Place::Float { width, height, .. } => (width, height),
            Place::Docked(_) => {
                let Some(rect) = self.rect(id, area) else { return };
                (rect.width, if panel.collapsed { id.height() } else { rect.height })
            }
        };
        let at = Anchor::new(clamp(width, position, area), [width, HEADER], area);
        self.place(id, Place::Float { at, width, height });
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
        if matches!(self.panel(id).place, Place::Float { .. })
            && let Some(from) = self.order.iter().position(|&panel| panel == id)
        {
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

    /// Unscrolled row geometry. The SDK scroll handle positions the actual rows.
    pub fn arrange(&self, area: [f32; 2]) -> Vec<(PanelId, Rect)> {
        let mut panels = Vec::new();
        for side in [Side::Left, Side::Right] {
            let column = if side == Side::Left { LEFT_COLUMN } else { RIGHT_COLUMN };
            let x = if side == Side::Left {
                GAP
            } else {
                area[0] - column + GAP
            };
            let rows: Vec<_> = self.members(Some(side)).collect();
            let height = |id: PanelId| {
                if self.panel(id).collapsed {
                    HEADER
                } else if id == PanelId::Adjustments {
                    ADJUSTMENTS_MIN
                } else {
                    id.height()
                }
            };
            let needed = GAP + rows.iter().map(|&id| height(id) + GAP).sum::<f32>();
            let mut y = GAP;
            for id in rows {
                let mut tall = height(id);
                if id == PanelId::Adjustments && !self.panel(id).collapsed {
                    tall += (area[1] - needed).max(0.0);
                }
                panels.push((id, Rect { x, y, width: column - 2.0 * GAP, height: tall }));
                y += tall + GAP;
            }
        }
        for id in self.members(None) {
            let panel = self.panel(id);
            if let Place::Float { at, width, height } = panel.place {
                let [x, y] = clamp(width, at.resolve([width, HEADER], area), area);
                panels.push((id, Rect { x, y, width, height: if panel.collapsed { HEADER } else { height } }));
            }
        }
        panels
    }
}

/// Keep the whole width and at least the header of a panel inside the area.
fn clamp(width: f32, position: [f32; 2], area: [f32; 2]) -> [f32; 2] {
    inside_area(position, [width, HEADER], area)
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
        use PanelId::*;
        assert_eq!(layout.members(Some(Side::Left)).collect::<Vec<_>>(), [Masks, OriginalImage, Histogram, ZoneSystem]);
        assert_eq!(layout.members(Some(Side::Right)).collect::<Vec<_>>(), [Levels, Adjustments]);
        let area = [1400., 1100.];
        for id in PanelId::STARTING {
            let panel = layout.rect(id, area).unwrap();
            assert!(panel.height > HEADER && panel.y + panel.height <= area[1] - GAP);
        }
    }

    #[test]
    fn docked_panels_stack_and_adjustments_fills_the_rest() {
        let layout = Layout::default();
        let levels = rect(&layout, PanelId::Levels);
        let adjustments = rect(&layout, PanelId::Adjustments);
        assert_eq!(adjustments.y, levels.y + levels.height + GAP);
        assert_eq!(adjustments.y + adjustments.height, AREA[1] - GAP);
        assert_eq!(layout.rect(PanelId::Adjustments, [1400.0, 300.0]).unwrap().height, ADJUSTMENTS_MIN);
    }

    #[test]
    fn a_pinned_panel_stays_put() {
        let mut layout = Layout::with_masks_and_loupe();
        layout.toggle_pinned(PanelId::Masks);
        layout.dock(PanelId::Masks, Side::Right);
        layout.nudge(PanelId::Masks, [50.0, 50.0], AREA);
        layout.float(PanelId::Masks, AREA);
        assert_eq!(layout.panel(PanelId::Masks).place, Place::Docked(Side::Left));
        layout.toggle_pinned(PanelId::Masks);
        layout.dock(PanelId::Masks, Side::Right);
        assert_eq!(layout.panel(PanelId::Masks).place, Place::Docked(Side::Right));
    }

    #[test]
    fn a_moved_panel_is_clamped_and_follows_a_shrinking_window() {
        let mut layout = Layout::with_masks_and_loupe();
        layout.nudge(PanelId::Loupe, [5000.0, 5000.0], AREA);
        inside(&layout, AREA);
        inside(&layout, [600.0, 300.0]);
        // Growing again restores where it was put.
        assert_eq!(rect(&layout, PanelId::Loupe).x, 1140.0);
    }

    #[test]
    fn a_moved_panel_keeps_its_size() {
        let mut layout = Layout::with_masks_and_loupe();
        layout.move_to(PanelId::Adjustments, [500.0, 200.0], AREA);
        let moved = rect(&layout, PanelId::Adjustments);
        assert_eq!((moved.x, moved.y, moved.height), (500.0, 200.0, 818.0));
    }

    #[test]
    fn the_toolbar_follows_its_home_until_moved_and_stays_inside() {
        let mut layout = Layout::with_masks_and_loupe();
        let size = [200.0, 34.0];
        assert_eq!(layout.toolbar([500.0, 600.0], size, AREA), [500.0, 600.0]);
        layout.move_toolbar([40.0, 50.0], size, AREA);
        assert_eq!(layout.toolbar([500.0, 600.0], size, AREA), [40.0, 50.0]);
        layout.move_toolbar([5000.0, 5000.0], size, AREA);
        assert_eq!(layout.toolbar([500.0, 600.0], size, AREA), [1200.0, 816.0]);
    }

    #[test]
    fn closing_collapsing_and_raising() {
        let mut layout = Layout::with_masks_and_loupe();
        layout.float(PanelId::Masks, AREA);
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
        let mut layout = Layout::with_masks_and_loupe();
        layout.move_to(PanelId::Adjustments, [1080.0, 16.0], AREA);
        layout.move_to(PanelId::Masks, [20.0, 30.0], AREA);
        layout.move_toolbar([600.0, 800.0], [220.0, 40.0], AREA);

        let adjustments = layout.rect(PanelId::Adjustments, wide).unwrap();
        assert_eq!((adjustments.x, adjustments.y), (2080.0, 16.0), "as far from the right edge as before");
        let masks = layout.rect(PanelId::Masks, wide).unwrap();
        assert_eq!((masks.x, masks.y), (20.0, 30.0));
        assert_eq!(layout.toolbar([0.0, 0.0], [220.0, 40.0], wide)[1], 1200.0, "as far from the bottom");
        // Back at the first size, everything is where it was put.
        assert_eq!(rect(&layout, PanelId::Adjustments).x, 1080.0);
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
                layout.set_hidden(id, false);
                layout.dock(id, side);
                clear_of_the_photo(&layout);
            }
        }
    }
}
