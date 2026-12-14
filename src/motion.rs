//! prism_ui's springs on the UI thread: navigation_dock.dart `_Spring`, the
//! floating bar's lens (`_FloatingNavigationBarState`) and `ElasticPress`.
//! Slint reports the pointer; a timer runs only while something still moves.
use crate::{AppWindow, ElasticState, Motion};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
}
/// Whether changes glide; previews leave this off and see every end at once.
pub fn enabled() -> bool {
    ENABLED.get()
}
#[cfg(test)]
pub fn enable_for_test() {
    ENABLED.set(true);
}

/// SpringDescription of unit mass.
#[derive(Clone, Copy)]
struct Law {
    stiffness: f32,
    damping: f32,
}
fn ratio(stiffness: f32, ratio: f32) -> Law {
    Law { stiffness, damping: 2.0 * ratio * stiffness.sqrt() }
}
/// SpringDescription.withDurationAndBounce.
fn bounce(ms: f32, bounce: f32) -> Law {
    ratio((std::f32::consts::TAU / (ms / 1000.0)).powi(2), 1.0 - bounce)
}
fn press_law() -> Law {
    ratio(311.0, 0.593)
}
fn follow_law() -> Law {
    ratio(1024.0, 0.9)
}
fn jelly_law() -> Law {
    ratio(100.0, 0.4)
}
fn track_law() -> Law {
    bounce(120.0, 0.0)
}
fn lift_law() -> Law {
    bounce(250.0, 0.0)
}
fn travel_law() -> Law {
    bounce(400.0, 0.15)
}
fn settle_law() -> Law {
    bounce(500.0, 0.32)
}
fn hover_law() -> Law {
    bounce(260.0, 0.18)
}
fn fade_law() -> Law {
    bounce(200.0, 0.0)
}

struct Spring {
    value: f32,
    velocity: f32,
    target: f32,
    law: Law,
    moving: bool,
    rest: f32,
}
impl Spring {
    fn new(value: f32, rest: f32) -> Self {
        Self { value, velocity: 0.0, target: value, law: ratio(1.0, 1.0), moving: false, rest }
    }
    fn to(&mut self, target: f32, law: Law) {
        self.target = target;
        self.law = law;
        self.moving = true;
    }
    fn jump(&mut self, value: f32) {
        *self = Self::new(value, self.rest);
    }
    fn acceleration(&self) -> f32 {
        if self.moving { self.law.stiffness * (self.target - self.value) - self.law.damping * self.velocity } else { 0.0 }
    }
    /// SpringSimulation's closed form, from where the spring now stands.
    fn advance(&mut self, t: f32) {
        if !self.moving {
            return;
        }
        let (x, v, half) = (self.value - self.target, self.velocity, self.law.damping / 2.0);
        let gap = self.law.stiffness - half * half;
        let (x, v) = if gap > 1e-2 {
            let w = gap.sqrt();
            let (sin, cos, fall) = ((w * t).sin(), (w * t).cos(), (-half * t).exp());
            let b = (v + half * x) / w;
            (fall * (x * cos + b * sin), fall * ((b * w - half * x) * cos - (x * w + half * b) * sin))
        } else {
            let (b, fall) = (v + half * x, (-half * t).exp());
            (fall * (x + b * t), fall * (b - half * (x + b * t)))
        };
        if x.abs() < self.rest && v.abs() < self.rest * self.law.stiffness.sqrt() {
            self.jump(self.target);
        } else {
            (self.value, self.velocity) = (self.target + x, v);
        }
    }
}

fn saturate(value: f32) -> f32 {
    1.0 - 2.0 / ((2.0 * value).exp() + 1.0)
}
fn rubber_band(overshoot: f32, limit: f32) -> f32 {
    limit * (1.0 - 1.0 / (overshoot.abs() * 0.55 / limit + 1.0)) * overshoot.signum()
}
/// ElasticPress.growthOf.
fn growth(side: f32) -> f32 {
    (16.0 / side.max(1.0)).min(0.25)
}

const HOVER_MAGNET: f32 = 0.2;
const HOVER_SWELL: f32 = 0.4;
const OVERDRAG: f32 = 0.35;

/// The bar as its last event found it: even cells between two insets.
#[derive(Clone, Copy, Default)]
struct Bar {
    width: f32,
    height: f32,
    inset: f32,
    count: i32,
    current: i32,
}
impl Bar {
    fn last(&self) -> i32 {
        (self.count - 1).max(0)
    }
    fn cell(&self) -> f32 {
        ((self.width - 2.0 * self.inset) / self.count.max(1) as f32).max(1.0)
    }
    /// _positionAt: whole at the cells' centers, held back past the ends.
    fn position(&self, x: f32) -> f32 {
        let at = (x - self.inset) / self.cell() - 0.5;
        let last = self.last() as f32;
        if at < 0.0 {
            rubber_band(at, OVERDRAG)
        } else if at > last {
            last + rubber_band(at - last, OVERDRAG)
        } else {
            at
        }
    }
    fn index(&self, position: f32) -> i32 {
        (position.round() as i32).clamp(0, self.last())
    }
    fn lean(&self, position: f32) -> f32 {
        let index = self.index(position) as f32;
        index + (position - index) * HOVER_MAGNET
    }
}

struct Dock {
    bar: Bar,
    lens: Spring,
    lift: Spring,
    hover: Spring,
    show: Spring,
    swell: Spring,
    stretch: Spring,
    jelly: Spring,
    parallax: Vec<Spring>,
    down: bool,
    pressed: Option<i32>,
    press_x: f32,
    dragging: bool,
    dropping: bool,
    cursor: Option<f32>,
    hover_at: Option<f32>,
    track: VecDeque<(Instant, f32)>,
}
impl Dock {
    fn new() -> Self {
        let spring = || Spring::new(0.0, 1e-3);
        Self {
            bar: Bar::default(),
            lens: spring(),
            lift: spring(),
            hover: spring(),
            show: spring(),
            swell: spring(),
            stretch: spring(),
            jelly: Spring::new(0.0, 3e-3),
            parallax: Vec::new(),
            down: false,
            pressed: None,
            press_x: 0.0,
            dragging: false,
            dropping: false,
            cursor: None,
            hover_at: None,
            track: VecDeque::new(),
        }
    }
    fn springs(&mut self) -> impl Iterator<Item = &mut Spring> {
        [&mut self.lens, &mut self.lift, &mut self.hover, &mut self.show, &mut self.swell, &mut self.stretch, &mut self.jelly]
            .into_iter()
            .chain(self.parallax.iter_mut())
    }
    fn moving(&mut self) -> bool {
        self.springs().any(|s| s.moving)
    }
    fn lens_rest(&self) -> f32 {
        match self.hover_at {
            Some(at) if self.bar.index(at) == self.bar.current => self.bar.lean(at),
            _ => self.bar.current as f32,
        }
    }
    /// didUpdateWidget: the destination chosen, however it was.
    fn select(&mut self, bar: Bar) {
        let first = self.bar.count == 0;
        self.bar = bar;
        self.parallax.truncate(bar.count.max(0) as usize);
        while self.parallax.len() < bar.count.max(0) as usize {
            self.parallax.push(Spring::new(0.0, 1e-3));
        }
        let rest = self.lens_rest();
        if first {
            self.lens.jump(rest);
        } else if self.pressed.is_none() && self.lens.target != rest {
            self.lens.to(rest, travel_law());
        }
        self.lean_content();
    }
    fn lean_content(&mut self) {
        for (index, parallax) in self.parallax.iter_mut().enumerate() {
            let offset = self.hover_at.map_or(0.0, |at| at - index as f32);
            let target = if offset.abs() > 0.5 { 0.0 } else { offset * HOVER_MAGNET * 0.5 };
            if target != parallax.target {
                parallax.to(target, hover_law());
            }
        }
    }
    /// A lens headed to a just-tapped destination is left for `select`.
    fn lean_lens(&mut self) {
        if self.pressed.is_some() || self.bar.index(self.lens.target) != self.bar.current {
            return;
        }
        let rest = self.lens_rest();
        if self.lens.target != rest {
            self.lens.to(rest, hover_law());
        }
    }
    fn show_hover(&mut self) {
        let Some(cursor) = self.cursor else { return };
        if self.down || self.bar.count == 0 {
            return;
        }
        let position = self.bar.position(cursor);
        let target = self.bar.lean(position);
        self.hover_at = Some(position);
        self.lean_content();
        if self.show.target == 0.0 && self.show.value == 0.0 {
            self.hover.jump(target);
        } else {
            self.hover.to(target, hover_law());
        }
        self.show.to(1.0, fade_law());
        self.lean_lens();
    }
    fn settle_swell(&mut self, law: Law) {
        let target = if self.cursor.is_some() { HOVER_SWELL } else { 0.0 };
        if !self.down && self.swell.target != target {
            self.swell.to(target, law);
        }
    }
    fn hide_hover(&mut self) {
        self.show.to(0.0, fade_law());
        self.hover_at = None;
        self.lean_content();
    }
    fn enter(&mut self, x: f32) {
        self.cursor = Some(x);
        self.show_hover();
        self.settle_swell(settle_law());
    }
    fn exit(&mut self) {
        self.cursor = None;
        self.hide_hover();
        self.lean_lens();
        self.settle_swell(settle_law());
    }
    fn press(&mut self, x: f32) {
        if self.down || self.bar.count == 0 {
            return;
        }
        self.down = true;
        self.track.clear();
        self.track.push_back((Instant::now(), x));
        self.hide_hover();
        self.swell.to(1.0, press_law());
        let index = self.bar.index(self.bar.position(x));
        self.pressed = Some(index);
        self.press_x = x;
        self.dragging = false;
        self.dropping = false;
        self.lift.to(1.0, lift_law());
        self.lens.to(index as f32, travel_law());
    }
    fn slide(&mut self, x: f32) {
        if self.pressed.is_none() || !self.down {
            return;
        }
        let now = Instant::now();
        self.track.push_back((now, x));
        while self.track.front().is_some_and(|(at, _)| now - *at > Duration::from_millis(100)) {
            self.track.pop_front();
        }
        // kTouchSlop.
        if !self.dragging && (x - self.press_x).abs() < 18.0 {
            return;
        }
        self.dragging = true;
        let overshoot = x - x.clamp(0.0, self.bar.width);
        self.stretch.to(rubber_band(overshoot, self.bar.height.max(1.0) * 7.0 / 32.0), track_law());
        let position = self.bar.position(x);
        self.lens.to(position, follow_law());
        self.pressed = Some(self.bar.index(position));
    }
    fn velocity(&self) -> f32 {
        match (self.track.front(), self.track.back()) {
            // A finger held still before it lifts throws nothing.
            (Some((from, a)), Some((to, b))) if *to > *from && to.elapsed() < Duration::from_millis(40) => {
                (b - a) / (*to - *from).as_secs_f32()
            }
            _ => 0.0,
        }
    }
    /// The destination a release picks: a flick carries it one further at
    /// most.
    fn release(&mut self, commit: bool) -> Option<i32> {
        if !std::mem::take(&mut self.down) {
            return None;
        }
        let mut pressed = self.pressed.take()?;
        if commit && self.dragging {
            let lead = self.velocity() / self.bar.cell() * 0.1;
            pressed = ((self.lens.target + lead).round() as i32).clamp(pressed - 1, pressed + 1).clamp(0, self.bar.last());
        }
        self.track.clear();
        self.dragging = false;
        self.dropping = true;
        self.lens.to(if commit { pressed } else { self.bar.current } as f32, travel_law());
        self.drop_lift();
        self.stretch.to(0.0, press_law());
        self.show_hover();
        self.settle_swell(press_law());
        commit.then_some(pressed)
    }
    /// The lens stays lifted until it has risen all the way and arrived.
    fn drop_lift(&mut self) {
        if self.dropping && !self.down && self.lift.value >= 0.975 && (self.lens.target - self.lens.value).abs() <= 0.04 {
            self.dropping = false;
            self.lift.to(0.0, lift_law());
        }
    }
    fn advance(&mut self, t: f32) {
        self.springs().for_each(|s| s.advance(t));
        // _wobble.
        let velocity = self.lens.velocity;
        let along = if velocity == 0.0 { 0.0 } else { velocity.signum() };
        let braking = (-self.lens.acceleration() * along).max(0.0);
        let target = 0.2 * saturate(velocity.abs() / 3.0) - 0.15 * saturate(braking / 25.0);
        if target != self.jelly.target {
            self.jelly.to(target, jelly_law());
        }
        self.drop_lift();
    }
    /// Without motion, every spring at its end.
    fn finish(&mut self) {
        self.springs().for_each(|s| s.jump(s.target));
        self.drop_lift();
        self.lift.jump(self.lift.target);
    }
}

/// _ElasticPressState without its hover, for a panel of `size`.
struct Elastic {
    size: (f32, f32),
    lift: Spring,
    pull: [Spring; 2],
    origin: Option<(f32, f32)>,
    releasing: bool,
}
impl Elastic {
    fn new() -> Self {
        let spring = || Spring::new(0.0, 1e-3);
        Self { size: (1.0, 1.0), lift: spring(), pull: [spring(), spring()], origin: None, releasing: false }
    }
    fn press(&mut self, x: f32, y: f32) {
        self.origin = Some((x, y));
        self.releasing = false;
        self.lift.to(1.0, press_law());
    }
    fn drag(&mut self, x: f32, y: f32) {
        let Some(origin) = self.origin else { return };
        let limit = self.size.0.min(self.size.1).max(1.0) * 7.0 / 32.0;
        self.pull[0].to(rubber_band(x - origin.0, limit), track_law());
        self.pull[1].to(rubber_band(y - origin.1, limit), track_law());
    }
    fn release(&mut self) {
        if self.origin.take().is_some() {
            self.pull.iter_mut().for_each(|s| s.to(0.0, press_law()));
            self.releasing = true;
            self.settle();
        }
    }
    /// A tap rises all the way before it falls.
    fn settle(&mut self) {
        if self.releasing && self.lift.value >= 0.975 {
            self.releasing = false;
            self.lift.to(0.0, press_law());
        }
    }
    fn moving(&self) -> bool {
        self.lift.moving || self.pull.iter().any(|s| s.moving)
    }
    fn advance(&mut self, t: f32) {
        self.lift.advance(t);
        self.pull.iter_mut().for_each(|s| s.advance(t));
        self.settle();
    }
    fn state(&self) -> ElasticState {
        let swell = 1.0 + self.lift.value * growth(self.size.0.max(self.size.1));
        ElasticState {
            x: self.pull[0].value,
            y: self.pull[1].value,
            scale_x: swell * (1.0 + self.pull[0].value.abs() / self.size.0 * 0.5),
            scale_y: swell * (1.0 + self.pull[1].value.abs() / self.size.1 * 0.5),
        }
    }
}

struct Stage {
    dock: Dock,
    elastic: Vec<Elastic>,
    states: Rc<VecModel<ElasticState>>,
    parallax: Rc<VecModel<f32>>,
    last: Option<Instant>,
}
impl Stage {
    fn show(&self, motion: &Motion) {
        let dock = &self.dock;
        motion.set_lens(dock.lens.value);
        motion.set_lift(dock.lift.value);
        motion.set_hover(dock.hover.value);
        motion.set_hover_show(dock.show.value.clamp(0.0, 1.0));
        motion.set_jelly(dock.jelly.value);
        motion.set_pull(dock.stretch.value);
        motion.set_swell(1.0 + dock.swell.value * growth(dock.bar.width));
        while self.parallax.row_count() > dock.parallax.len() {
            self.parallax.remove(self.parallax.row_count() - 1);
        }
        for (index, spring) in dock.parallax.iter().enumerate() {
            if index >= self.parallax.row_count() {
                self.parallax.push(spring.value);
            } else if self.parallax.row_data(index) != Some(spring.value) {
                self.parallax.set_row_data(index, spring.value);
            }
        }
        for (index, elastic) in self.elastic.iter().enumerate() {
            let state = elastic.state();
            if self.states.row_data(index).as_ref() != Some(&state) {
                self.states.set_row_data(index, state);
            }
        }
    }
    fn moving(&mut self) -> bool {
        self.dock.moving() || self.elastic.iter().any(Elastic::moving)
    }
}

pub fn install(window: &AppWindow, animate: bool) {
    ENABLED.set(animate);
    let motion = window.global::<Motion>();
    let pressed: Vec<_> = motion.get_elastic().iter().collect();
    let stage = Rc::new(RefCell::new(Stage {
        dock: Dock::new(),
        elastic: pressed.iter().map(|_| Elastic::new()).collect(),
        states: Rc::new(VecModel::from(pressed)),
        parallax: Rc::new(VecModel::default()),
        last: None,
    }));
    motion.set_elastic(ModelRc::from(stage.borrow().states.clone()));
    motion.set_parallax(ModelRc::from(stage.borrow().parallax.clone()));
    motion.set_live(true);
    let timer = Rc::new(slint::Timer::default());
    let weak = window.as_weak();
    // Shows where things stand, and keeps stepping while any of them moves.
    let run: Rc<dyn Fn()> = Rc::new({
        let stage = stage.clone();
        move || {
            let Some(window) = weak.upgrade() else { return };
            let mut state = stage.borrow_mut();
            if !enabled() {
                state.dock.finish();
                state.elastic.iter_mut().for_each(|e| *e = Elastic::new());
            }
            state.show(&window.global::<Motion>());
            if !state.moving() || timer.running() {
                return;
            }
            state.last = Some(Instant::now());
            let (stage, weak, ticking) = (stage.clone(), weak.clone(), Rc::downgrade(&timer));
            timer.start(slint::TimerMode::Repeated, Duration::from_millis(8), move || {
                let Some(window) = weak.upgrade() else { return };
                let mut state = stage.borrow_mut();
                let now = Instant::now();
                let t = state.last.replace(now).map_or(0.0, |last| (now - last).as_secs_f32());
                state.dock.advance(t);
                state.elastic.iter_mut().for_each(|e| e.advance(t));
                if !state.moving() {
                    ticking.upgrade().inspect(|timer| timer.stop());
                }
                state.show(&window.global::<Motion>());
            });
        }
    });
    let (state, go) = (stage.clone(), run.clone());
    motion.on_select(move |width, height, inset, count, current| {
        state.borrow_mut().dock.select(Bar { width, height, inset, count, current });
        go();
    });
    let (state, go) = (stage.clone(), run.clone());
    motion.on_dock(move |event, x| {
        let picked = {
            let dock = &mut state.borrow_mut().dock;
            match event.as_str() {
                "hover" => dock.enter(x),
                "exit" => dock.exit(),
                "down" => dock.press(x),
                "move" => dock.slide(x),
                _ => {}
            }
            if event == "up" || event == "cancel" { dock.release(event == "up") } else { None }
        };
        go();
        picked.unwrap_or(-1)
    });
    motion.on_press(move |index, event, x, y, width, height| {
        if let Some(elastic) = stage.borrow_mut().elastic.get_mut(index as usize) {
            elastic.size = (width.max(1.0), height.max(1.0));
            match event.as_str() {
                "down" => elastic.press(x, y),
                "move" => elastic.drag(x, y),
                _ => elastic.release(),
            }
        }
        run();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(dock: &mut Dock) {
        for _ in 0..1000 {
            if !dock.moving() {
                return;
            }
            dock.advance(0.008);
        }
        panic!("never came to rest");
    }
    fn dock() -> Dock {
        let mut dock = Dock::new();
        dock.select(Bar { width: 358.0, height: 62.0, inset: 4.0, count: 5, current: 0 });
        dock
    }

    #[test]
    fn a_spring_keeps_its_speed_however_it_is_stepped() {
        for law in [travel_law(), press_law(), jelly_law(), lift_law()] {
            let (mut once, mut often) = (Spring::new(0.0, 1e-6), Spring::new(0.0, 1e-6));
            once.to(1.0, law);
            often.to(1.0, law);
            once.advance(0.1);
            (0..10).for_each(|_| often.advance(0.01));
            assert!((once.value - often.value).abs() < 1e-3, "{} {}", once.value, often.value);
            assert!((once.velocity - often.velocity).abs() < 0.05);
        }
    }

    #[test]
    fn the_lens_stretches_on_its_way_and_rests_on_the_choice() {
        let mut dock = dock();
        assert_eq!(dock.lens.value, 0.0, "the first choice does not glide in");
        dock.press(320.0);
        assert_eq!(dock.release(true), Some(4));
        let (mut wide, mut narrow, mut lifted) = (0.0f32, 0.0f32, 0.0f32);
        for _ in 0..500 {
            dock.advance(0.008);
            wide = wide.max(dock.jelly.value);
            narrow = narrow.min(dock.jelly.value);
            lifted = lifted.max(dock.lift.value);
        }
        assert!(wide > 0.05 && narrow < -0.01 && lifted > 0.97, "{wide} {narrow} {lifted}");
        let bar = Bar { current: 4, ..dock.bar };
        dock.select(bar);
        settle(&mut dock);
        assert_eq!((dock.lens.value, dock.lift.value, dock.jelly.value), (4.0, 0.0, 0.0));
    }

    #[test]
    fn a_drag_follows_and_a_cancelled_one_goes_back() {
        let mut dock = dock();
        dock.press(39.0);
        dock.slide(45.0);
        assert!(!dock.dragging, "within the slop");
        dock.slide(179.0);
        dock.slide(500.0);
        assert!(dock.lens.target > 4.0 && dock.lens.target < 4.35, "held back past the end");
        assert!(dock.stretch.target > 0.0);
        assert_eq!(dock.release(false), None);
        settle(&mut dock);
        assert_eq!((dock.lens.value, dock.stretch.value), (0.0, 0.0));
    }

    #[test]
    fn a_hover_leans_toward_the_cursor_and_leaves_with_it() {
        let mut dock = dock();
        dock.enter(204.0);
        settle(&mut dock);
        assert!(dock.hover.value > 2.0 && dock.hover.value < 2.1 && dock.show.value == 1.0);
        assert!(dock.parallax[2].value > 0.0 && dock.parallax[1].value == 0.0);
        dock.exit();
        settle(&mut dock);
        assert_eq!((dock.show.value, dock.parallax[2].value, dock.swell.value), (0.0, 0.0, 0.0));
    }

    #[test]
    fn a_tap_rises_all_the_way_before_it_falls() {
        let mut button = Elastic::new();
        button.size = (104.0, 104.0);
        button.press(50.0, 50.0);
        button.release();
        let mut most = 0.0f32;
        for _ in 0..400 {
            button.advance(0.008);
            most = most.max(button.state().scale_x);
        }
        assert!(most > 1.14, "{most}");
        assert!(!button.moving() && button.state().scale_x == 1.0);
    }
}
