//! usage_bars.dart and usage_bars_motion.dart (v0.9.7 `3346d4c5`), with
//! usage_summary.dart's _UsageRing: the usage chart's bars morph one per
//! group between periods and offsets, the peak label follows the scale, and
//! the proxy ring springs to the new share.
//!
//! The springs and the matching of old bars to new ones follow upstream; the
//! bodies they produce are handed to Slint, which draws them as rectangles.
//! A 16 ms timer runs only while something moves.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate, Timelike};
use slint::{ComponentHandle, Model, Timer, TimerMode, VecModel};

use crate::spring::Spring;
use crate::usage::{self, Period, Range, Sum};
use crate::{AppWindow, Motion, Usage, UsageBody, UsageRingView};

/// A SpringDescription.withDampingRatio of unit mass: (√stiffness, ratio).
type Desc = (f64, f64);

/// usageSpring.
const USAGE: Desc = (17.320508075688775, 0.67);
const EXIT_FADE: Desc = (35.0, 1.0);
const ENTER_FADE: Desc = (24.0, 1.0);
/// _UsageRingState._blendSpring.
const BLEND: Desc = (24.0, 1.0);
/// usageRingStagger.
const RING_STAGGER: f64 = 0.065;

const EMPTY_HEIGHT: f64 = 3.0;
const SIDE_FADE: f64 = 0.85;
const SPLIT_ENTER_DELAY: f64 = 0.070;

/// UsageSpring: a value that springs from wherever it stands, after an
/// optional delay.
#[derive(Clone)]
struct USpring {
    clamp01: bool,
    value: f64,
    target: f64,
    start_value: f64,
    start_time: f64,
    delay: f64,
    sim: Option<Spring>,
}

impl USpring {
    fn new(value: f64) -> Self {
        USpring { clamp01: false, value, target: value, start_value: value, start_time: 0.0, delay: 0.0, sim: None }
    }

    fn clamped(value: f64) -> Self {
        USpring { clamp01: true, ..USpring::new(value) }
    }

    fn snap(&mut self, value: f64, t: f64) {
        *self = USpring { clamp01: self.clamp01, start_time: t, ..USpring::new(value) };
    }

    fn pinned(&self, value: f64) -> bool {
        self.clamp01 && ((self.target <= 0.0 && value <= 0.0) || (self.target >= 1.0 && value >= 1.0))
    }

    fn value_at(&self, t: f64) -> f64 {
        let Some(sim) = self.sim else { return self.value };
        let dt = t - (self.start_time + self.delay);
        if dt <= 0.0 {
            return self.start_value;
        }
        let value = sim.x(dt);
        if self.clamp01 && self.target <= 0.0 && value <= 0.0 {
            return 0.0;
        }
        if self.clamp01 && self.target >= 1.0 && value >= 1.0 {
            return 1.0;
        }
        value
    }

    fn velocity_at(&self, t: f64) -> f64 {
        let Some(sim) = self.sim else { return 0.0 };
        let dt = t - (self.start_time + self.delay);
        if dt <= 0.0 || self.pinned(sim.x(dt)) {
            return 0.0;
        }
        sim.dx(dt)
    }

    fn is_done(&self, t: f64, tolerance: f64) -> bool {
        let Some(sim) = self.sim else { return true };
        let dt = t - (self.start_time + self.delay);
        if dt <= 0.0 {
            return false;
        }
        let x = sim.x(dt);
        if self.pinned(x) {
            return true;
        }
        (x - self.target).abs() <= tolerance && sim.dx(dt).abs() <= tolerance * 6.0
    }

    fn retarget(&mut self, target: f64, t: f64, desc: Desc, delay: f64) {
        let x = self.value_at(t);
        let mut v = self.velocity_at(t);
        if self.clamp01 {
            if target <= 0.0 && x <= 0.0 {
                return self.snap(0.0, t);
            }
            if target >= 1.0 && x >= 1.0 {
                return self.snap(1.0, t);
            }
            if (x <= 0.0 && v < 0.0) || (x >= 1.0 && v > 0.0) {
                v = 0.0;
            }
        }
        self.value = x;
        self.start_value = x;
        self.target = target;
        self.start_time = t;
        self.delay = if v.abs() > 1e-4 { 0.0 } else { delay };
        if (target - x).abs() < 1e-6 && v.abs() < 1e-6 {
            self.sim = None;
            self.value = target;
            return;
        }
        self.sim = Some(Spring::new(desc.0, desc.1, x, target, v));
    }

    fn to(&mut self, target: f64, t: f64, desc: Desc) {
        self.retarget(target, t, desc, 0.0);
    }
}

/// _Key: a bar's share of the chart's width.
type Key = (f64, f64);

fn within(inner: Key, outer: Key) -> bool {
    let mid = (inner.0 + inner.1) / 2.0;
    inner.1 - inner.0 <= outer.1 - outer.0 + 1e-9 && mid >= outer.0 && mid < outer.1
}

/// _isFuture: an hour or day still to come.
fn is_future(range: &Range, index: usize, today: NaiveDate, hour: u32) -> bool {
    let today = usage::day_of(today);
    if range.period == Period::Day {
        return range.from() > today || (range.from() == today && index as u32 > hour);
    }
    usage::day_of(range.date_of_bar(index)) > today
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    left: f64,
    right: f64,
    height: f64,
    proxy: f64,
    active: f64,
    opacity: f64,
}

impl Look {
    fn center(&self) -> f64 {
        (self.left + self.right) / 2.0
    }
}

struct Body {
    key: Key,
    slot: i32,
    exiting: bool,
    entering: bool,
    future: bool,
    left: USpring,
    right: USpring,
    height: USpring,
    proxy: USpring,
    active: USpring,
    opacity: USpring,
    drawn: Look,
}

impl Body {
    fn new(key: Key, init: Look) -> Self {
        Body {
            key,
            slot: -1,
            exiting: false,
            entering: false,
            future: false,
            left: USpring::new(init.left),
            right: USpring::new(init.right),
            height: USpring::new(init.height),
            proxy: USpring::new(init.proxy),
            active: USpring::new(init.active),
            opacity: USpring::clamped(init.opacity),
            drawn: init,
        }
    }

    fn center_at(&self, t: f64) -> f64 {
        (self.left.value_at(t) + self.right.value_at(t)) / 2.0
    }

    fn sample(&mut self, t: f64, max_height: f64) {
        let h = self.height.value_at(t).clamp(0.0, max_height);
        self.drawn = Look {
            left: self.left.value_at(t),
            right: self.right.value_at(t),
            height: h,
            proxy: self.proxy.value_at(t).clamp(0.0, h),
            active: self.active.value_at(t).clamp(0.0, 1.0),
            opacity: self.opacity.value_at(t).clamp(0.0, 1.0),
        };
    }

    fn is_done(&self, t: f64) -> bool {
        self.left.is_done(t, 0.04)
            && self.right.is_done(t, 0.04)
            && self.height.is_done(t, 0.04)
            && self.proxy.is_done(t, 0.04)
            && self.active.is_done(t, 0.005)
            && self.opacity.is_done(t, 0.004)
    }

    fn drive_to(&mut self, dst: Look, t: f64) {
        self.left.to(dst.left, t, USAGE);
        self.right.to(dst.right, t, USAGE);
        self.height.to(dst.height, t, USAGE);
        self.proxy.to(dst.proxy, t, USAGE);
        self.active.to(dst.active, t, USAGE);
        self.opacity.to(1.0, t, ENTER_FADE);
    }
}

/// Where a chart's bars stand once at rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub width: f64,
    pub height: f64,
    pub wide: bool,
}

/// UsageBars.spacingOf.
fn spacing_of(period: Period, wide: bool) -> f64 {
    match (period, wide) {
        (Period::Week, false) => 14.0,
        (Period::Week, true) => 28.0,
        (_, false) => 3.0,
        (_, true) => 6.0,
    }
}

struct Layout {
    chart_height: f64,
    spacing: f64,
    extent: f64,
    peak: f64,
    keys: Vec<Key>,
    future: Vec<bool>,
    looks: Vec<Look>,
}

impl Layout {
    fn new(range: &Range, bars: &[Sum], geometry: Geometry, today: NaiveDate, hour: u32) -> Self {
        let spacing = spacing_of(range.period, geometry.wide);
        let max_width: f64 = if geometry.wide { 44.0 } else { 28.0 };
        let chart_height = geometry.height;
        let peak = bars.iter().map(Sum::total).max().unwrap_or(0) as f64;
        let count = bars.len();
        let slot = if count == 0 { 0.0 } else { (geometry.width - spacing * (count as f64 - 1.0)) / count as f64 };
        let bar_width = max_width.min(slot.max(0.0));
        let mut layout = Layout {
            chart_height,
            spacing,
            extent: geometry.width + spacing,
            peak,
            keys: Vec::new(),
            future: Vec::new(),
            looks: Vec::new(),
        };
        for (i, bar) in bars.iter().enumerate() {
            let left = i as f64 * (slot + spacing) + (slot - bar_width) / 2.0;
            let total = bar.total() as f64;
            let height = if total > 0.0 { EMPTY_HEIGHT.max(chart_height * total / peak) } else { EMPTY_HEIGHT };
            layout.keys.push((i as f64 / count as f64, (i + 1) as f64 / count as f64));
            layout.future.push(total == 0.0 && is_future(range, i, today, hour));
            let proxy = bar.proxy() as f64;
            layout.looks.push(Look {
                left,
                right: left + bar_width,
                height,
                proxy: if proxy == 0.0 { 0.0 } else { height.min(2f64.max(height * proxy / total)) },
                active: if total > 0.0 { 1.0 } else { 0.0 },
                opacity: 1.0,
            });
        }
        layout
    }

    fn len(&self) -> usize {
        self.keys.len()
    }
}

/// _Motion: the bodies on screen and the springs between layouts.
struct Bars {
    bodies: Vec<Body>,
    layout: Option<Layout>,
    scale: USpring,
    settled: bool,
}

impl Bars {
    fn new() -> Self {
        Bars { bodies: Vec::new(), layout: None, scale: USpring::new(0.0), settled: true }
    }

    fn settle(&mut self, next: Layout, t: f64) {
        self.settled = true;
        self.scale.snap(next.peak, t);
        self.bodies = (0..next.len())
            .map(|i| {
                let mut body = Body::new(next.keys[i], next.looks[i]);
                body.slot = i as i32;
                body.future = next.future[i];
                body
            })
            .collect();
        self.layout = Some(next);
    }

    fn scale_at(&self, t: f64) -> f64 {
        self.scale.value_at(t).max(0.0)
    }

    fn resting_at(&self, t: f64) -> bool {
        self.scale.is_done(t, 1f64.max(self.scale.target * 0.002)) && self.bodies.iter().all(|b| b.is_done(t))
    }

    fn sample(&mut self, t: f64) {
        if self.settled {
            return;
        }
        let max_height = self.layout.as_ref().map_or(0.0, |l| l.chart_height);
        for body in &mut self.bodies {
            body.sample(t, max_height);
        }
        self.bodies.retain(|b| !(b.exiting && b.drawn.opacity <= 0.002));
    }

    fn retarget(&mut self, next: Layout, t: f64) {
        self.sample(t);
        if !self.settled {
            for body in &mut self.bodies {
                let look = body.drawn;
                body.key = ((look.left + next.spacing / 2.0) / next.extent, (look.right + next.spacing / 2.0) / next.extent);
            }
        }
        for body in &mut self.bodies {
            body.slot = -1;
        }
        let (mut held, open, exiting) = self.match_members(&next, t);
        let mut spawned = Vec::new();
        let fresh = self.plan_splits(&next, t, &mut held, &open, &exiting, &mut spawned);
        for (&slot, &keeper) in &held {
            let body = &mut self.bodies[keeper];
            body.exiting = false;
            body.entering = false;
            body.future = next.future[slot];
            body.key = next.keys[slot];
            body.drive_to(next.looks[slot], t);
        }
        self.plan_fresh_and_exits(&next, t, &fresh, &exiting, &mut spawned);
        self.bodies.extend(spawned);

        let from = self.scale.value_at(t);
        let same_count = self.layout.as_ref().is_some_and(|l| l.len() == next.len());
        let target = if next.peak > 0.0 || !same_count { next.peak } else { from };
        if from <= 0.0 && next.peak > 0.0 {
            self.scale.snap(next.peak, t);
        } else {
            self.scale.to(target, t, USAGE);
        }
        self.layout = Some(next);
        self.settled = false;
    }

    /// _matchMembers: for each new bar the old ones it takes in; the nearest
    /// stays and the rest leave.
    fn match_members(&mut self, next: &Layout, t: f64) -> (HashMap<usize, usize>, Vec<usize>, HashSet<usize>) {
        let mut held = HashMap::new();
        let mut open = Vec::new();
        let mut exiting = HashSet::new();
        for j in 0..next.len() {
            if next.future[j] {
                let same = self.bodies.iter().position(|b| {
                    b.future && b.slot == -1 && within(b.key, next.keys[j]) && within(next.keys[j], b.key)
                });
                match same {
                    Some(k) => {
                        self.bodies[k].slot = j as i32;
                        held.insert(j, k);
                    }
                    None => open.push(j),
                }
                continue;
            }
            let mut members: Vec<usize> = (0..self.bodies.len())
                .filter(|&k| {
                    let b = &self.bodies[k];
                    !b.future && b.slot == -1 && within(b.key, next.keys[j])
                })
                .collect();
            if members.is_empty() {
                open.push(j);
                continue;
            }
            let target = next.looks[j].center();
            let bodies = &self.bodies;
            members.sort_by(|&a, &b| {
                let (a, b) = (&bodies[a], &bodies[b]);
                let (da, db) = ((a.center_at(t) - target).abs(), (b.center_at(t) - target).abs());
                if (da - db).abs() > 0.25 {
                    return da.total_cmp(&db);
                }
                if (a.drawn.opacity - b.drawn.opacity).abs() > 0.25 {
                    return b.drawn.opacity.total_cmp(&a.drawn.opacity);
                }
                if (a.drawn.height - b.drawn.height).abs() > 0.5 {
                    return b.drawn.height.total_cmp(&a.drawn.height);
                }
                a.drawn.left.total_cmp(&b.drawn.left)
            });
            self.bodies[members[0]].slot = j as i32;
            held.insert(j, members[0]);
            exiting.extend(members.into_iter().skip(1));
        }
        (held, open, exiting)
    }

    /// _planSplits: a new bar inside an old one grows out of it.
    fn plan_splits(
        &mut self,
        next: &Layout,
        t: f64,
        held: &mut HashMap<usize, usize>,
        open: &[usize],
        exiting: &HashSet<usize>,
        spawned: &mut Vec<Body>,
    ) -> Vec<usize> {
        // In the order the parents were first found, as Dart's map keeps it.
        let mut children: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut fresh = Vec::new();
        for &j in open {
            let parent = if next.future[j] {
                None
            } else {
                (0..self.bodies.len()).find(|&k| {
                    let b = &self.bodies[k];
                    !b.future
                        && ((b.slot == -1 && !exiting.contains(&k)) || (b.slot != -1 && held.contains_key(&(b.slot as usize))))
                        && within(next.keys[j], b.key)
                })
            };
            match parent {
                None => fresh.push(j),
                Some(k) => match children.iter_mut().find(|(p, _)| *p == k) {
                    Some((_, slots)) => slots.push(j),
                    None => children.push((k, vec![j])),
                },
            }
        }
        for (parent, mut slots) in children {
            let slot = self.bodies[parent].slot;
            if slot != -1 {
                held.remove(&(slot as usize));
                slots.push(slot as usize);
            }
            let center = self.bodies[parent].center_at(t);
            slots.sort_by(|&a, &b| {
                let (la, lb) = (next.looks[a], next.looks[b]);
                let (da, db) = ((la.center() - center).abs(), (lb.center() - center).abs());
                if (da - db).abs() > 0.25 {
                    return da.total_cmp(&db);
                }
                if (la.height - lb.height).abs() > 0.5 {
                    return lb.height.total_cmp(&la.height);
                }
                a.cmp(&b)
            });
            let best = slots[0];
            let body = &mut self.bodies[parent];
            body.slot = best as i32;
            body.exiting = false;
            body.entering = false;
            body.key = next.keys[best];
            body.drive_to(next.looks[best], t);
            for &slot in &slots[1..] {
                let dst = next.looks[slot];
                let mut body = Body::new(
                    next.keys[slot],
                    Look {
                        height: if dst.active > 0.0 { EMPTY_HEIGHT.max(dst.height * SIDE_FADE) } else { dst.height },
                        proxy: dst.proxy * SIDE_FADE,
                        opacity: 0.0,
                        ..dst
                    },
                );
                body.slot = slot as i32;
                body.entering = true;
                body.height.retarget(dst.height, t, USAGE, SPLIT_ENTER_DELAY);
                body.proxy.retarget(dst.proxy, t, USAGE, SPLIT_ENTER_DELAY);
                body.opacity.retarget(1.0, t, ENTER_FADE, SPLIT_ENTER_DELAY);
                spawned.push(body);
            }
        }
        fresh
    }

    /// _planFreshAndExits: new bars rise from the floor; the old ones left
    /// over dip and fade where they stand.
    fn plan_fresh_and_exits(&mut self, next: &Layout, t: f64, fresh: &[usize], exiting: &HashSet<usize>, spawned: &mut Vec<Body>) {
        for &slot in fresh {
            let dst = next.looks[slot];
            let mut body = Body::new(next.keys[slot], Look { height: 0.0, proxy: 0.0, opacity: 0.0, ..dst });
            body.slot = slot as i32;
            body.future = next.future[slot];
            body.entering = true;
            body.height.to(dst.height, t, USAGE);
            body.proxy.to(dst.proxy, t, USAGE);
            body.opacity.to(1.0, t, ENTER_FADE);
            spawned.push(body);
        }
        for (k, body) in self.bodies.iter_mut().enumerate() {
            if body.slot == -1 || exiting.contains(&k) {
                body.slot = -1;
                body.exiting = true;
                body.entering = false;
                let cur = body.drawn;
                let dipped = if cur.active > 0.0 { EMPTY_HEIGHT.max(cur.height * SIDE_FADE) } else { cur.height };
                body.left.to(cur.left, t, EXIT_FADE);
                body.right.to(cur.right, t, EXIT_FADE);
                body.height.to(dipped, t, USAGE);
                body.proxy.to(cur.proxy * SIDE_FADE, t, USAGE);
                body.opacity.to(0.0, t, EXIT_FADE);
            }
        }
    }

    /// _BarsPainter.paint's order: leaving, then arriving, then the rest.
    fn drawn(&self) -> Vec<UsageBody> {
        let order = |b: &Body| if b.exiting { 0 } else if b.entering { 1 } else { 2 };
        let mut bodies: Vec<&Body> = self.bodies.iter().collect();
        bodies.sort_by_key(|b| order(b));
        bodies
            .into_iter()
            .map(|b| {
                let look = b.drawn;
                UsageBody {
                    left: look.left as f32,
                    width: (look.right - look.left).max(0.0) as f32,
                    height: look.height as f32,
                    proxy: look.proxy as f32,
                    active: look.active as f32,
                    opacity: look.opacity as f32,
                    slot: b.slot,
                }
            })
            .collect()
    }
}

/// _UsageRingState: the proxy share and how far the ring has gone grey.
struct Ring {
    value: USpring,
    empty: USpring,
    target_empty: bool,
    moving: bool,
}

impl Ring {
    fn targets(sum: &Sum) -> (f64, f64) {
        if sum.total() == 0 { (0.0, 1.0) } else { (sum.proxy_percent() as f64 / 100.0, 0.0) }
    }

    fn new(sum: &Sum) -> Self {
        let (value, empty) = Ring::targets(sum);
        Ring { value: USpring::clamped(value), empty: USpring::clamped(empty), target_empty: sum.total() == 0, moving: false }
    }

    fn snap(&mut self, sum: &Sum, t: f64) {
        let (value, empty) = Ring::targets(sum);
        self.value.snap(value, t);
        self.empty.snap(empty, t);
        self.target_empty = sum.total() == 0;
        self.moving = false;
    }

    fn retarget(&mut self, sum: &Sum, t: f64) {
        let (value, empty) = Ring::targets(sum);
        self.target_empty = sum.total() == 0;
        if (self.value.target - value).abs() <= 1e-6 && (self.empty.target - empty).abs() <= 1e-6 {
            return;
        }
        let delay = if self.moving { 0.0 } else { RING_STAGGER };
        self.value.retarget(value, t, USAGE, delay);
        self.empty.retarget(empty, t, BLEND, delay);
        self.moving = true;
    }

    fn step(&mut self, t: f64) {
        if self.moving && self.value.is_done(t, 0.001) && self.empty.is_done(t, 0.005) {
            let (value, empty) = (self.value.target, self.empty.target);
            self.value.snap(value, t);
            self.empty.snap(empty, t);
            self.moving = false;
        }
    }

    fn view(&self, t: f64) -> UsageRingView {
        let value = self.value.value_at(t).clamp(0.0, 1.0);
        UsageRingView {
            value: value as f32,
            empty: self.empty.value_at(t).clamp(0.0, 1.0) as f32,
            dash: self.target_empty && value < 0.005,
            percent: (value * 100.0).round() as i32,
        }
    }
}

/// One chart: what it shows and where it stands.
struct Chart {
    bars: Bars,
    data: Option<(Range, Vec<Sum>)>,
    geometry: Option<Geometry>,
    shown: Option<(Range, Vec<Sum>, Geometry)>,
    model: Rc<VecModel<UsageBody>>,
}

impl Chart {
    fn new() -> Self {
        Chart { bars: Bars::new(), data: None, geometry: None, shown: None, model: Rc::new(VecModel::default()) }
    }

    fn moving(&self) -> bool {
        !self.bars.settled
    }

    /// _UsageBarsState._commit.
    fn commit(&mut self, t: f64, live: bool, today: NaiveDate, hour: u32) {
        let (Some((range, bars)), Some(geometry)) = (self.data.as_ref(), self.geometry) else { return };
        if geometry.width <= 0.0 {
            return;
        }
        let relaid = self.shown.as_ref().is_none_or(|(_, _, g)| *g != geometry);
        let changed = self.shown.as_ref().is_none_or(|(r, b, _)| r != range || b != bars);
        let layout = Layout::new(range, bars, geometry, today, hour);
        if relaid || (!live && (changed || self.moving())) {
            self.bars.settle(layout, t);
        } else if changed {
            self.bars.retarget(layout, t);
        }
        self.shown = Some((*range, bars.clone(), geometry));
    }

    fn step(&mut self, t: f64) {
        if self.moving() && self.bars.resting_at(t) {
            if let Some(layout) = self.bars.layout.take() {
                self.bars.settle(layout, t);
            }
        }
        self.bars.sample(t);
        let drawn = self.bars.drawn();
        if self.model.row_count() == drawn.len() {
            for (i, body) in drawn.into_iter().enumerate() {
                if self.model.row_data(i).as_ref() != Some(&body) {
                    self.model.set_row_data(i, body);
                }
            }
        } else {
            self.model.set_vec(drawn);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Main,
    Detail,
}

struct State {
    epoch: Instant,
    /// A clock the previews move by hand.
    held: Option<f64>,
    main: Chart,
    detail: Chart,
    /// The figures' rings, each with what it was last asked to show.
    rings: [(Option<Ring>, Option<String>); 2],
    timer: Timer,
    window: Option<slint::Weak<AppWindow>>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

impl State {
    fn now(&self) -> f64 {
        self.held.unwrap_or_else(|| self.epoch.elapsed().as_secs_f64())
    }

    fn chart(&mut self, which: Which) -> &mut Chart {
        match which {
            Which::Main => &mut self.main,
            Which::Detail => &mut self.detail,
        }
    }

    fn moving(&self) -> bool {
        self.main.moving() || self.detail.moving() || self.rings.iter().any(|(r, _)| r.as_ref().is_some_and(|r| r.moving))
    }
}

fn with<R>(window: &AppWindow, f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let state = s.get_or_insert_with(|| State {
            epoch: Instant::now(),
            held: None,
            main: Chart::new(),
            detail: Chart::new(),
            rings: [(None, None), (None, None)],
            timer: Timer::default(),
            window: None,
        });
        if state.window.is_none() {
            state.window = Some(window.as_weak());
            let g = window.global::<Usage>();
            g.set_bodies(state.main.model.clone().into());
            g.set_detail_bodies(state.detail.model.clone().into());
        }
        f(state)
    })
}

fn live(window: &AppWindow, state: &State) -> bool {
    state.held.is_some() || window.global::<Motion>().get_live()
}

/// Shows where everything stands, and keeps the timer going while any of it
/// moves.
fn frame(window: &AppWindow, state: &mut State) {
    let t = state.now();
    state.main.step(t);
    state.detail.step(t);
    let g = window.global::<Usage>();
    g.set_settled(state.main.bars.settled);
    g.set_detail_settled(state.detail.bars.settled);
    if state.main.bars.layout.is_some() {
        g.set_peak(crate::usage_ui::traffic(state.main.bars.scale_at(t).round() as i64).into());
    }
    for (i, (ring, _)) in state.rings.iter_mut().enumerate() {
        let Some(ring) = ring else { continue };
        ring.step(t);
        let view = ring.view(t);
        if i == 0 { g.set_ring_main(view) } else { g.set_ring_detail(view) }
    }
    if state.held.is_some() || !state.moving() {
        state.timer.stop();
    } else if !state.timer.running() {
        let weak = state.window.clone();
        state.timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
            let Some(window) = weak.as_ref().and_then(|w| w.upgrade()) else { return };
            STATE.with(|s| {
                if let Some(state) = s.borrow_mut().as_mut() {
                    frame(&window, state);
                }
            });
        });
    }
}

fn commit(window: &AppWindow, state: &mut State, which: Which) {
    let live = live(window, state);
    let t = state.now();
    let now = Local::now();
    state.chart(which).commit(t, live, now.date_naive(), now.hour());
    frame(window, state);
}

/// The chart's bars, from what the worker read.
pub fn set_bars(window: &AppWindow, which: Which, range: &Range, bars: &[Sum]) {
    with(window, |state| {
        let chart = state.chart(which);
        if chart.data.as_ref().is_some_and(|(r, b)| r == range && b == bars) {
            return;
        }
        chart.data = Some((*range, bars.to_vec()));
        commit(window, state, which);
    });
}

/// A chart that leaves the screen starts afresh when it comes back, as a new
/// UsageBars would.
pub fn forget(window: &AppWindow, which: Which) {
    with(window, |state| {
        let chart = state.chart(which);
        chart.shown = None;
        chart.data = None;
        let slot = if which == Which::Main { 0 } else { 1 };
        state.rings[slot] = (None, None);
    });
}

/// The chart's size, from Slint.
pub fn set_geometry(window: &AppWindow, which: Which, geometry: Geometry) {
    with(window, |state| {
        if state.chart(which).geometry == Some(geometry) {
            return;
        }
        state.chart(which).geometry = Some(geometry);
        commit(window, state, which);
    });
}

/// _UsageRing.didUpdateWidget: the ring springs to a new share; one that
/// stands for something else (another item's detail) starts there.
pub fn set_ring(window: &AppWindow, which: Which, owner: &str, sum: &Sum) {
    with(window, |state| {
        let live = live(window, state);
        let t = state.now();
        let (ring, shown) = &mut state.rings[if which == Which::Main { 0 } else { 1 }];
        match ring {
            Some(ring) if shown.as_deref() == Some(owner) => {
                if live { ring.retarget(sum, t) } else { ring.snap(sum, t) }
            }
            _ => *ring = Some(Ring::new(sum)),
        }
        *shown = Some(owner.to_string());
        frame(window, state);
    });
}

pub fn install(window: &AppWindow) {
    let weak = window.as_weak();
    window.global::<Usage>().on_geometry(move |chart, width, height, wide| {
        let Some(window) = weak.upgrade() else { return };
        let which = if chart == "detail" { Which::Detail } else { Which::Main };
        set_geometry(&window, which, Geometry { width: width as f64, height: height as f64, wide });
    });
}

/// The previews' clock: holds time still so a frame shows the chart part way
/// through a change.
pub fn preview_hold(window: &AppWindow, seconds: Option<f64>) {
    with(window, |state| {
        state.held = seconds;
        frame(window, state);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(proxy: i64, direct: i64) -> Sum {
        Sum { proxy_down: proxy, direct_down: direct, ..Sum::default() }
    }

    fn layout(range: &Range, bars: &[Sum]) -> Layout {
        let today = range.last;
        Layout::new(range, bars, Geometry { width: 600.0, height: 132.0, wide: false }, today, 23)
    }

    fn rest(bars: &mut Bars, from: f64) -> f64 {
        let mut t = from;
        while !bars.resting_at(t) {
            t += 0.016;
            bars.sample(t);
            assert!(t < from + 5.0, "the bars should come to rest");
        }
        t
    }

    #[test]
    fn a_spring_settles_on_its_target_after_its_delay() {
        let mut s = USpring::new(0.0);
        s.retarget(10.0, 1.0, USAGE, 0.07);
        assert_eq!(s.value_at(1.05), 0.0);
        assert!(s.value_at(1.3) > 0.0);
        assert!(!s.is_done(1.3, 0.04));
        assert!(s.is_done(4.0, 0.04));
        assert!((s.value_at(4.0) - 10.0).abs() < 0.04);
        let mut fade = USpring::clamped(1.0);
        fade.to(0.0, 0.0, EXIT_FADE);
        assert!((0.0..=1.0).contains(&fade.value_at(0.05)));
        assert!(fade.is_done(2.0, 0.004));
    }

    #[test]
    fn bars_scale_to_the_peak_and_empty_ones_keep_a_sliver() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let range = Range::new(Period::Week, 0, today);
        let bars = [sum(100, 100), sum(0, 50), Sum::default(), Sum::default(), Sum::default(), Sum::default(), Sum::default()];
        let l = layout(&range, &bars);
        assert_eq!(l.peak, 200.0);
        assert_eq!(l.looks[0].height, 132.0);
        assert_eq!(l.looks[0].proxy, 66.0);
        assert_eq!(l.looks[1].height, 33.0);
        assert_eq!(l.looks[2].height, EMPTY_HEIGHT);
        assert_eq!(l.looks[2].active, 0.0);
        assert!(l.looks[0].right - l.looks[0].left <= 28.0);
    }

    #[test]
    fn a_switch_morphs_one_bar_per_group_and_comes_to_rest() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let week = Range::new(Period::Week, 0, today);
        let month = Range::new(Period::Month, 0, today);
        let days: Vec<Sum> = (0..7).map(|i| sum(10 + i, 5)).collect();
        let month_days: Vec<Sum> = (0..month.bar_count() as i64).map(|i| sum(3 + i % 5, 2)).collect();
        let mut bars = Bars::new();
        bars.settle(layout(&week, &days), 0.0);
        bars.retarget(layout(&month, &month_days), 0.0);
        assert!(!bars.settled);
        // Each of the seven old bars is kept by one new bar; the rest grow
        // out of them or rise from the floor.
        let kept = bars.bodies.iter().filter(|b| !b.entering && !b.exiting).count();
        assert_eq!(kept, 7);
        assert_eq!(bars.bodies.iter().filter(|b| !b.exiting).count(), month.bar_count());
        let t = rest(&mut bars, 0.0);
        let l = bars.layout.take().unwrap();
        let looks = l.looks.clone();
        bars.settle(l, t);
        assert!(bars.settled);
        assert_eq!(bars.bodies.len(), month.bar_count());
        for (body, look) in bars.bodies.iter().zip(&looks) {
            assert_eq!(body.drawn, *look);
        }
    }

    #[test]
    fn a_fold_lets_the_extra_bars_fade_where_they_stand() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let month = Range::new(Period::Month, 0, today);
        let week = Range::new(Period::Week, 0, today);
        let month_days: Vec<Sum> = (0..month.bar_count() as i64).map(|i| sum(3 + i % 5, 2)).collect();
        let days: Vec<Sum> = (0..7).map(|i| sum(10 + i, 5)).collect();
        let mut bars = Bars::new();
        bars.settle(layout(&month, &month_days), 0.0);
        bars.retarget(layout(&week, &days), 0.0);
        let leaving = bars.bodies.iter().filter(|b| b.exiting).count();
        assert_eq!(leaving, month.bar_count() - 7);
        let t = rest(&mut bars, 0.0);
        assert!(bars.bodies.iter().all(|b| !b.exiting), "the leaving bars are gone once faded, at {t}");
        assert_eq!(bars.bodies.len(), 7);
        // Leaving and arriving bars are drawn under the rest.
        let drawn = bars.drawn();
        assert_eq!(drawn.len(), 7);
    }

    #[test]
    fn hours_still_to_come_are_future_and_match_only_their_like() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let range = Range::new(Period::Day, 0, today);
        assert!(!is_future(&range, 15, today, 15));
        assert!(is_future(&range, 16, today, 15));
        let yesterday = Range::new(Period::Day, 1, today);
        assert!(!is_future(&yesterday, 23, today, 0));
        let week = Range::new(Period::Week, 0, today);
        let sunday = (0..7).find(|&i| week.date_of_bar(i) == week.last).unwrap();
        assert_eq!(is_future(&week, sunday, today, 0), week.last > today);
    }

    #[test]
    fn the_ring_waits_a_beat_then_springs_to_the_new_share() {
        let mut ring = Ring::new(&sum(30, 70));
        assert_eq!(ring.view(0.0).percent, 30);
        ring.retarget(&sum(80, 20), 1.0);
        assert!(ring.moving);
        assert_eq!(ring.view(1.05).percent, 30);
        let mut t = 1.0;
        while ring.moving {
            t += 0.016;
            ring.step(t);
            assert!(t < 4.0);
        }
        assert_eq!(ring.view(t).percent, 80);
        ring.retarget(&Sum::default(), t);
        let mut end = t;
        while ring.moving {
            end += 0.016;
            ring.step(end);
        }
        let view = ring.view(end);
        assert!(view.dash);
        assert_eq!(view.empty, 1.0);
    }
}
