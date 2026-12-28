//! Where the islands of one screen go.
use crate::state::State;
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{AppsAlign, Edge, Island, SmallerButtons};
use smooth_core::layout::{fit_apps, grow, row, Item, Placed};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let order = &st.cfg.bar.order;
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    let mut items: Vec<_> = order.iter().map(|i| Item { kind: *i, w: if *i == Island::Apps { 0.0 } else { bar::size(st, sh, *ctx, *i).0 } }).collect();
    // Keep the user's position in the order even when all favourite apps are closed.
    items.retain(|i| i.kind != Island::Tray || i.w > 0.0);
    // The apps take what the others leave.
    let n = st.tasks_on(ctx.monitor).len();
    loop {
        let others: f32 = items.iter().filter(|i| i.kind != Island::Apps).map(|i| i.w + GAP).sum();
        let room = ctx.w - MARGIN * 2.0 - others;
        ctx.small = match st.cfg.bar.smaller_buttons {
            SmallerButtons::Never => false,
            SmallerButtons::Always => true,
            SmallerButtons::WhenFull => {
                let least = 10.0 + bar::SLOT;
                room < least || fit_apps(n, bar::SLOT, least, room) < n
            }
        };
        let slot = bar::slot_width(st, *ctx);
        let least = 10.0 + slot;
        ctx.apps = fit_apps(n, slot, least, room);
        if ctx.apps >= n.min(4) && room >= least {
            break;
        }
        // Too tight: apps matter more than the widgets, and those furthest from the pill go first.
        let far = |i: &Item<Island>| order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid);
        let Some(out) = items.iter().filter(|i| !i.kind.fixed()).max_by_key(|i| far(i)).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = bar::size(st, sh, *ctx, Island::Apps).0;
    }
    // When islands have been placed freely, keep each one where it was dropped and resolve only overlaps.
    let mut placed = if st.cfg.bar.free_place && !st.cfg.bar.positions.is_empty() {
        let mut placed: Vec<Placed<Island>> = items
            .iter()
            .map(|i| {
                let default = match i.kind {
                    Island::Apps if st.cfg.bar.apps_align == AppsAlign::Left => 0.0,
                    Island::Apps if st.cfg.bar.apps_align == AppsAlign::Right => 1.0,
                    Island::ShowDesktop => 1.0,
                    _ => 0.5,
                };
                let f = st.cfg.bar.positions.get(&i.kind).copied().unwrap_or(default);
                Placed { kind: i.kind, x: x_of(f, i.w, ctx.w), w: i.w }
            })
            .collect();
        spread(&mut placed, ctx.w, GAP, MARGIN);
        if let Some((i, s)) = grown {
            let f = st.cfg.bar.positions.get(&i).copied().unwrap_or(0.5);
            let hold = if f < 0.35 { 0.0 } else if f > 0.65 { 1.0 } else { 0.5 };
            placed = make_room(placed, i, s.0, hold, ctx.w, GAP, MARGIN);
        }
        placed
    } else {
        // At the end of the row, the button for the desktop goes to the corner, where Windows has its own.
        // With `apps_align` Left or Right, the Apps island stays on that side too (immediately left of ShowDesktop on the right).
        let corner = items.pop_if(|i| i.kind == Island::ShowDesktop).map(|i| Placed { kind: i.kind, x: (ctx.w - MARGIN - i.w).floor(), w: i.w });
        let align = st.cfg.bar.apps_align;
        let pinned_item = if align != AppsAlign::Center { items.iter().position(|i| i.kind == Island::Apps).map(|at| items.remove(at)) } else { None };
        let mut placed = row(&items, ctx.w, GAP);
        let (mut pinned_apps, mut corner) = match (align, pinned_item) {
            (AppsAlign::Right, Some(apps)) => {
                let at_corner = corner.map(|c| Placed { kind: apps.kind, x: (c.x - GAP - apps.w).floor(), w: apps.w });
                let at_edge = Placed { kind: apps.kind, x: (ctx.w - MARGIN - apps.w).floor(), w: apps.w };
                let mut use_corner = false;
                if let (Some(a), Some(_)) = (at_corner, corner) {
                    shift_into(&mut placed, MARGIN, a.x - GAP);
                    use_corner = placed.last().is_none_or(|p| p.x + p.w + GAP <= a.x);
                }
                if use_corner {
                    (at_corner, corner)
                } else {
                    if let Some(c) = corner {
                        items.push(Item { kind: c.kind, w: c.w });
                    }
                    placed = row(&items, ctx.w, GAP);
                    shift_into(&mut placed, MARGIN, at_edge.x - GAP);
                    (Some(at_edge), None)
                }
            }
            (AppsAlign::Left, Some(apps)) => {
                let at_left = Placed { kind: apps.kind, x: MARGIN, w: apps.w };
                let min_x = at_left.x + at_left.w + GAP;
                let max_x = corner.map_or(ctx.w - MARGIN, |c| c.x - GAP);
                shift_into(&mut placed, min_x, max_x);
                let use_corner = corner.is_some() && placed.first().is_none_or(|p| p.x >= min_x) && placed.last().is_none_or(|p| p.x + p.w <= max_x);
                if !use_corner && corner.is_some() {
                    if let Some(c) = corner {
                        items.push(Item { kind: c.kind, w: c.w });
                    }
                    placed = row(&items, ctx.w, GAP);
                    shift_into(&mut placed, min_x, ctx.w - MARGIN);
                    (Some(at_left), None)
                } else {
                    (Some(at_left), corner)
                }
            }
            _ => {
                let corner = corner.filter(|c| {
                    let room = placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x);
                    if !room {
                        items.push(Item { kind: c.kind, w: c.w });
                        placed = row(&items, ctx.w, GAP);
                    }
                    room
                });
                (None, corner)
            }
        };
        if let Some((i, s)) = grown {
            // A panel stays over its island, and one from the side opens away from the pill.
            let at = order.iter().position(|o| *o == i).unwrap_or(mid);
            let hold = match at.cmp(&mid) {
                Ordering::Less => 1.0,
                Ordering::Equal => 0.5,
                Ordering::Greater => 0.0,
            };
            if let Some(a) = pinned_apps {
                if placed.iter().any(|p| p.kind == i) {
                    let edge_apps = if align == AppsAlign::Right && corner.is_some() { Placed { kind: a.kind, x: (ctx.w - MARGIN - a.w).floor(), w: a.w } } else { a };
                    let (lo, hi) = if align == AppsAlign::Left { (a.x + a.w + GAP, corner.map_or(ctx.w - MARGIN, |c| c.x - GAP)) } else { (MARGIN, a.x - GAP) };
                    let (edge_lo, edge_hi) = if align == AppsAlign::Left { (edge_apps.x + edge_apps.w + GAP, ctx.w - MARGIN) } else { (MARGIN, edge_apps.x - GAP) };
                    if hi - lo >= s.0 {
                        placed = grow(&placed, i, s.0, hold, hi + lo, GAP, lo);
                    } else if edge_hi - edge_lo >= s.0 {
                        corner = None;
                        pinned_apps = Some(edge_apps);
                        placed = grow(&placed, i, s.0, hold, edge_hi + edge_lo, GAP, edge_lo);
                    } else {
                        corner = None;
                        pinned_apps = None;
                        placed = grow(&placed, i, s.0, hold, ctx.w, GAP, MARGIN);
                    }
                }
            } else {
                placed = grow(&placed, i, s.0, hold, ctx.w, GAP, MARGIN);
            }
        }
        // Like everything next to a panel, pinned islands leave when there is no room for both.
        if let Some(a) = pinned_apps {
            match align {
                AppsAlign::Left => {
                    if placed.first().is_none_or(|p| a.x + a.w + GAP <= p.x) {
                        placed.insert(0, a);
                    }
                    placed.extend(corner.filter(|c| placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x)));
                }
                _ => {
                    if placed.last().is_none_or(|p| p.x + p.w + GAP <= a.x) {
                        placed.push(a);
                        placed.extend(corner.filter(|c| a.x + a.w + GAP <= c.x));
                    }
                }
            }
        } else {
            placed.extend(corner.filter(|c| placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x)));
        }
        placed
    };
    if st.cfg.bar.stretch_apps && !grown.is_some_and(|(i, _)| i == Island::Apps) {
        stretch_apps(&mut placed, ctx.w, GAP, MARGIN);
    }
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let line = if bottom { ctx.h - MARGIN - bar::PILL_H / 2.0 } else { MARGIN + bar::PILL_H / 2.0 };
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::pill_height(st),
            _ => bar::H,
        };
        // Panels grow away from the edge.
        (p.kind, rect(p.x, if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 }, p.w, h))
    };
    placed.into_iter().map(place).collect()
}

/// Normalized position (0.0 left edge to 1.0 right edge) for an island of width `w` at `x`.
pub fn fraction(x: f32, w: f32, width: f32) -> f32 {
    let span = width - 2.0 * MARGIN - w;
    if span <= 0.0 { 0.0 } else { ((x - MARGIN) / span).clamp(0.0, 1.0) }
}
fn x_of(f: f32, w: f32, width: f32) -> f32 {
    let span = (width - 2.0 * MARGIN - w).max(0.0);
    (MARGIN + f.clamp(0.0, 1.0) * span).floor()
}
fn shift_into(row: &mut [Placed<Island>], min_x: f32, max_x: f32) {
    let (Some(first), Some(last)) = (row.first(), row.last()) else { return };
    let over = last.x + last.w - max_x;
    let dx = if over > 0.0 { -over.min((first.x - min_x).max(0.0)) } else { (min_x - first.x).max(0.0).min((max_x - last.x - last.w).max(0.0)) };
    for p in row.iter_mut() {
        p.x += dx;
    }
}
/// Resolve horizontal overlaps while keeping islands as close as possible to their placed x positions.
fn spread(row: &mut [Placed<Island>], width: f32, gap: f32, margin: f32) {
    row.sort_by(|a, b| a.x.total_cmp(&b.x));
    for p in row.iter_mut() {
        p.x = p.x.clamp(margin, (width - margin - p.w).max(margin));
    }
    for k in 1..row.len() {
        let min_x = row[k - 1].x + row[k - 1].w + gap;
        if row[k].x < min_x {
            row[k].x = min_x;
        }
    }
    if let Some(last) = row.last_mut() {
        let max_x = (width - margin - last.w).max(margin);
        if last.x > max_x {
            last.x = max_x;
        }
    }
    for k in (0..row.len().saturating_sub(1)).rev() {
        let max_x = row[k + 1].x - gap - row[k].w;
        if row[k].x > max_x {
            row[k].x = max_x.max(margin);
        }
    }
}
/// Grow `who` to `w` in free-place mode, pushing only overlapping neighbours away and dropping any that no longer fit.
fn make_room(row: Vec<Placed<Island>>, who: Island, w: f32, hold: f32, width: f32, gap: f32, margin: f32) -> Vec<Placed<Island>> {
    let Some(at) = row.iter().position(|p| p.kind == who) else { return row };
    let old = row[at];
    let new = Placed { x: (old.x + (old.w - w) * hold).round().clamp(margin, (width - margin - w).max(margin)), w, ..old };
    let mut out = vec![new];
    let mut limit = new.x - gap;
    for mut p in row[..at].iter().copied().rev() {
        if p.x + p.w > limit {
            p.x = limit - p.w;
        }
        if p.x < margin {
            break;
        }
        limit = p.x - gap;
        out.insert(0, p);
    }
    let mut limit = new.x + new.w + gap;
    for mut p in row[at + 1..].iter().copied() {
        if p.x < limit {
            p.x = limit;
        }
        if p.x + p.w > width - margin {
            break;
        }
        limit = p.x + p.w + gap;
        out.push(p);
    }
    out
}
/// Expand `Island::Apps` to fill the space between its nearest neighbours (or screen margins).
fn stretch_apps(placed: &mut [Placed<Island>], width: f32, gap: f32, margin: f32) {
    let Some(at) = placed.iter().position(|p| p.kind == Island::Apps) else { return };
    let lo = if at > 0 { placed[at - 1].x + placed[at - 1].w + gap } else { margin };
    let hi = if at + 1 < placed.len() { placed[at + 1].x - gap } else { width - margin };
    if hi - lo > placed[at].w {
        placed[at].x = lo;
        placed[at].w = (hi - lo).floor();
    }
}

/// Full-width edge-to-edge backing bar behind all pills.
pub fn backing(st: &State, ctx: Ctx) -> Rect {
    let h = bar::PILL_H + MARGIN * 2.0;
    let y = if st.cfg.bar.edge == Edge::Bottom { ctx.h - h } else { 0.0 };
    rect(0.0, y, ctx.w, h)
}
/// Keep the whole row clear, even when a notification makes the pill taller.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    let gap = if st.cfg.bar.magnify { 16.0 } else { 10.0 };
    let inset = MARGIN + bar::pill_height(st) + gap;
    let w = size.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
    let h = size.1.min((ctx.h - inset - MARGIN).max(1.0));
    let x = (from.cx() - w / 2.0).clamp(MARGIN, (ctx.w - w - MARGIN).max(MARGIN));
    let y = if st.cfg.bar.edge == Edge::Bottom { ctx.h - inset - h } else { inset };
    rect(x, y, w, h)
}
/// Like `popover`, anchored to the left margin.
pub fn left(st: &State, ctx: Ctx, size: (f32, f32)) -> Rect {
    popover(st, ctx, rect(0.0, 0.0, 0.0, 0.0), size)
}
/// Like `popover`, anchored to the right margin.
pub fn right(st: &State, ctx: Ctx, size: (f32, f32)) -> Rect {
    popover(st, ctx, rect(ctx.w, 0.0, 0.0, 0.0), size)
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let bottom = ctx.h - MARGIN - bar::PILL_H;
    let y = if st.cfg.bar.edge == Edge::Bottom { from.y.min(bottom + 3.0) - gap - s.1 } else { from.bottom().max(MARGIN + bar::PILL_H - 3.0) + gap };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    if if bottom { y > ctx.h - STRIP } else { y < STRIP } {
        return above(st, ctx, rect(x, if bottom { ctx.h - STRIP } else { STRIP }, 0.0, 0.0), s, 4.0);
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { apps: 0, small: false, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn popovers_clear_the_bar_on_both_edges() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (_, island) in &row {
                            match edge {
                                Edge::Bottom => assert!(r.bottom() + 10.0 <= island.y),
                                Edge::Top => assert!(r.y >= island.bottom() + 10.0),
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        st.cfg.bar.apps_align = AppsAlign::Center;
        st.cfg.bar.stretch_apps = false;
        let before = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.order.push(Island::ShowDesktop);
        let mut after = islands(&st, &sh, &mut ctx, None);
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        assert_eq!(after, before, "the others do not make room for it");
        // It gives way to a panel that needs its place.
        for (w, stays) in [(300.0, true), (1500.0, false)] {
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
            assert_eq!(v.iter().any(|(i, _)| *i == Island::ShowDesktop), stays);
        }
        // Anywhere else, and without room to stand apart, it is one of the row.
        st.cfg.bar.order.rotate_right(1);
        let v = islands(&st, &sh, &mut ctx, None);
        assert_eq!((v[0].0, v[0].1.right() + GAP), (Island::ShowDesktop, v[1].1.x));
        st.cfg.bar.order.rotate_left(1);
        let w = before.last().unwrap().1.right() - before[0].1.x + 2.0 * MARGIN + GAP + bar::H;
        let v = islands(&st, &sh, &mut screen(w, 864.0).0, None);
        assert_eq!(v[v.len() - 2].1.right() + GAP, v[v.len() - 1].1.x);
    }
    #[test]
    fn apps_and_start_align_left_and_right() {
        let sh = shared();
        for w in [1920.0, 1536.4, 1366.0, 1080.0] {
            let (mut ctx, mut st) = screen(w, 900.0);
            let v = islands(&st, &sh, &mut ctx, None);
            let (last_i, last_r) = *v.last().unwrap();
            assert_eq!(last_i, Island::Apps, "on {w}");
            assert!((w - MARGIN - 1.0..=w - MARGIN).contains(&last_r.right()), "{last_r:?} on {w}");
            // Adding ShowDesktop at the end keeps Apps directly to its left.
            st.cfg.bar.order.push(Island::ShowDesktop);
            let with_desktop = islands(&st, &sh, &mut ctx, None);
            let (desk_i, desk_r) = with_desktop[with_desktop.len() - 1];
            let (apps_i, apps_r) = with_desktop[with_desktop.len() - 2];
            assert_eq!((apps_i, desk_i), (Island::Apps, Island::ShowDesktop));
            assert!((w - MARGIN - 1.0..=w - MARGIN).contains(&desk_r.right()));
            assert!(apps_r.right() + GAP <= desk_r.x && desk_r.x - (apps_r.right() + GAP) <= 1.0);
            for pair in with_desktop.windows(2) {
                assert!(pair[0].1.right() + GAP <= pair[1].1.x, "{pair:?} on {w}");
            }
            // Left alignment anchors Apps to the left margin and keeps ShowDesktop in the right corner.
            st.cfg.bar.apps_align = AppsAlign::Left;
            let on_left = islands(&st, &sh, &mut ctx, None);
            assert_eq!((on_left[0].0, on_left[0].1.x), (Island::Apps, MARGIN), "on {w}");
            assert_eq!(on_left.last().unwrap().0, Island::ShowDesktop, "on {w}");
            for pair in on_left.windows(2) {
                assert!(pair[0].1.right() + GAP <= pair[1].1.x, "{pair:?} on {w}");
            }
            // Start and wider search results share the chosen margin on both edges.
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                for size in [(640.0, 615.0), (800.0, 478.0)] {
                    let rr = right(&st, ctx, size);
                    let ll = left(&st, ctx, size);
                    assert_eq!((rr.w, rr.h, ll.w, ll.h), (size.0, size.1, size.0, size.1));
                    assert!((rr.right() - (w - MARGIN)).abs() < 1e-3, "{rr:?} on {w}");
                    assert_eq!(ll.x, MARGIN, "{ll:?} on {w}");
                }
            }
        }
    }
    #[test]
    fn stretch_apps_fills_remaining_space() {
        let sh = shared();
        for align in [AppsAlign::Right, AppsAlign::Left, AppsAlign::Center] {
            let (mut ctx, mut st) = screen(1920.0, 1080.0);
            st.cfg.bar.apps_align = align;
            let v = islands(&st, &sh, &mut ctx, None);
            let at = v.iter().position(|x| x.0 == Island::Apps).unwrap();
            let apps = v[at].1;
            let lo = if at > 0 { v[at - 1].1.right() + GAP } else { MARGIN };
            let hi = if at + 1 < v.len() { v[at + 1].1.x - GAP } else { 1920.0 - MARGIN };
            assert_eq!(apps.x, lo, "{align:?}");
            assert!((hi - 1.0..=hi).contains(&apps.right()), "{align:?} {apps:?}");
            if align != AppsAlign::Center {
                assert!(apps.w > 200.0, "stretches even with no open apps: {align:?} {apps:?}");
            }
        }
    }
    #[test]
    fn free_placement_keeps_islands_where_dropped_without_overlap() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.stretch_apps = false;
        st.cfg.bar.apps_align = AppsAlign::Center;
        st.cfg.bar.positions.insert(Island::Cpu, 0.0);
        st.cfg.bar.positions.insert(Island::Pill, 0.25);
        st.cfg.bar.positions.insert(Island::Status, 1.0);
        let v = islands(&st, &sh, &mut ctx, None);
        let find = |k| v.iter().find(|x| x.0 == k).unwrap().1;
        assert_eq!(find(Island::Cpu).x, MARGIN);
        assert!((1920.0 - MARGIN - 1.0..=1920.0 - MARGIN).contains(&find(Island::Status).right()));
        assert!(find(Island::Pill).x < 600.0, "{:?}", find(Island::Pill));
        for pair in v.windows(2) {
            assert!(pair[0].1.right() + GAP <= pair[1].1.x, "{pair:?}");
        }
        // Growing the Pill pushes only overlapping neighbours, leaving Status pinned on the right.
        let grown = islands(&st, &sh, &mut ctx, Some((Island::Pill, (456.0, 700.0))));
        let status_after = grown.iter().find(|x| x.0 == Island::Status).unwrap().1;
        assert_eq!(status_after.x, find(Island::Status).x);
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        st.cfg.bar.apps_align = AppsAlign::Center;
        st.cfg.bar.stretch_apps = false;
        // One that may stand apart from the row has a test of its own.
        st.cfg.bar.order = Island::ALL.iter().copied().filter(|i| *i != Island::ShowDesktop).collect();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
    #[test]
    fn smaller_buttons_shrink_when_full_or_always() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1080.0, 900.0);
        let add_tasks = |st: &mut State, count: usize| {
            st.tasks = (0..count).map(|i| smooth_core::tasks::Task { id: format!("app{i}"), windows: vec![i as isize], pinned: false }).collect();
        };
        add_tasks(&mut st, 3);
        let _ = islands(&st, &sh, &mut ctx, None);
        assert!(!bar::use_small_buttons(&st, ctx));
        assert_eq!(bar::slot_width(&st, ctx), bar::SLOT);

        st.cfg.bar.smaller_buttons = SmallerButtons::Always;
        let _ = islands(&st, &sh, &mut ctx, None);
        assert!(bar::use_small_buttons(&st, ctx));
        assert_eq!(bar::slot_width(&st, ctx), bar::SMALL_SLOT);

        add_tasks(&mut st, 25);
        st.cfg.bar.smaller_buttons = SmallerButtons::Never;
        let _ = islands(&st, &sh, &mut ctx, None);
        assert!(!bar::use_small_buttons(&st, ctx));

        st.cfg.bar.smaller_buttons = SmallerButtons::WhenFull;
        let _ = islands(&st, &sh, &mut ctx, None);
        assert!(bar::use_small_buttons(&st, ctx));
        assert_eq!(bar::slot_width(&st, ctx), bar::SMALL_SLOT);
    }
}
