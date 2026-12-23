use super::*;

const COMPOSITING_MS: f32 = 1.0;
const COSTS: [f32; LEVELS] = [4.0, 5.5, 7.0, 9.0, 11.0];

#[derive(Clone, Copy, Debug)]
struct Load {
    refresh_hz: f32,
    factor: f32,
    timing: bool,
    forced: bool,
}

#[derive(Debug, Default)]
struct Trace {
    now_ms: f64,
    changes: Vec<(f64, Quality)>,
}

impl Trace {
    fn changes_after(&self, ms: f64) -> usize {
        self.changes.iter().filter(|(at, _)| *at > ms).count()
    }
}

fn run(governor: &mut Governor, trace: &mut Trace, load: Load, seconds: f64) {
    let refresh = 1000.0 / load.refresh_hz;
    let end = trace.now_ms + seconds * 1000.0;
    while trace.now_ms < end {
        let gpu = COSTS[governor.level().index()] * load.factor;
        let refreshes = if load.forced {
            1.0
        } else {
            ((gpu + COMPOSITING_MS) / refresh).ceil().max(1.0)
        };
        trace.now_ms += f64::from(refreshes * refresh);
        let sample = FrameSample {
            now_ms: trace.now_ms,
            gpu_ms: load.timing.then_some(gpu),
        };
        if let Some(level) = governor.observe(sample) {
            trace.changes.push((trace.now_ms, level));
        }
    }
}

fn first_frame(governor: &mut Governor, trace: &mut Trace) {
    trace.now_ms = 1000.0;
    governor.observe(FrameSample {
        now_ms: trace.now_ms,
        gpu_ms: None,
    });
}

#[test]
fn settles_where_the_frame_fits_and_then_holds() {
    let cases = [
        (60.0, 1.0, true, false, Quality::Full),
        (60.0, 1.5, true, false, Quality::High),
        (60.0, 2.5, true, false, Quality::Low),
        (120.0, 1.0, true, true, Quality::Medium),
        (120.0, 0.29, true, true, Quality::Full),
        (120.0, 0.54, true, true, Quality::Full),
        (240.0, 1.0, true, true, Quality::Minimum),
        (60.0, 1.5, false, false, Quality::High),
    ];
    for (refresh_hz, factor, timing, forced, expected) in cases {
        let mut governor = Governor::new(Quality::Full);
        let mut trace = Trace::default();
        first_frame(&mut governor, &mut trace);
        let load = Load {
            refresh_hz,
            factor,
            timing,
            forced,
        };
        run(&mut governor, &mut trace, load, 5.0);
        let settled = trace.now_ms;
        run(&mut governor, &mut trace, load, 20.0);
        assert_eq!(governor.level(), expected, "{load:?}: {:?}", trace.changes);
        let reached = trace
            .changes
            .iter()
            .find(|(_, level)| *level == expected)
            .map_or(1000.0, |(at, _)| *at);
        assert!(
            reached < 5000.0,
            "{load:?} reached {expected:?} at {reached} ms"
        );
        if timing {
            assert_eq!(
                trace.changes_after(settled),
                0,
                "{load:?}: {:?}",
                trace.changes
            );
        }
    }
}

#[test]
fn the_budget_follows_the_learned_refresh_rate() {
    let cases = [(60.0, 12.5), (120.0, 6.25), (240.0, 3.125)];
    for (refresh_hz, budget) in cases {
        let mut governor = Governor::new(Quality::Minimum);
        let mut trace = Trace::default();
        first_frame(&mut governor, &mut trace);
        let load = Load {
            refresh_hz,
            factor: 0.1,
            timing: true,
            forced: false,
        };
        run(&mut governor, &mut trace, load, 2.0);
        let state = governor.state();
        assert!((state.refresh_hz - refresh_hz).abs() < 0.5, "{state:?}");
        assert!((state.budget_ms - budget).abs() < 0.05, "{state:?}");
    }
}

#[test]
fn climbs_back_when_the_load_goes_away() {
    let mut governor = Governor::new(Quality::Full);
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let heavy = Load {
        refresh_hz: 60.0,
        factor: 2.8,
        timing: true,
        forced: false,
    };
    run(&mut governor, &mut trace, heavy, 10.0);
    assert_eq!(governor.level(), Quality::Minimum);
    let light = Load {
        factor: 1.0,
        ..heavy
    };
    let returned = trace.now_ms;
    run(&mut governor, &mut trace, light, 15.0);
    assert_eq!(governor.level(), Quality::Full, "{:?}", trace.changes);
    let climbed = trace.changes.last().map_or(0.0, |(at, _)| *at) - returned;
    assert!(climbed < 12_000.0, "took {climbed} ms");
    run(&mut governor, &mut trace, light, 25.0);
    assert_eq!(trace.changes_after(returned + 15_000.0), 0);
}

#[test]
fn a_cost_estimate_spoiled_by_a_transient_is_probed_again() {
    for factor in [0.7, 1.0] {
        let mut governor = Governor::new(Quality::Full);
        let mut trace = Trace::default();
        first_frame(&mut governor, &mut trace);
        let spike = Load {
            refresh_hz: 60.0,
            factor: 3.5,
            timing: true,
            forced: false,
        };
        run(&mut governor, &mut trace, spike, 1.0);
        let light = Load { factor, ..spike };
        run(&mut governor, &mut trace, light, 60.0);
        assert_eq!(
            trace.changes.first().map(|(_, level)| *level),
            Some(Quality::High)
        );
        assert_eq!(
            governor.level(),
            Quality::Full,
            "{factor}: {:?}",
            trace.changes
        );
    }
}

#[test]
fn a_single_slow_frame_changes_nothing() {
    let mut governor = Governor::new(Quality::Full);
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let load = Load {
        refresh_hz: 60.0,
        factor: 1.0,
        timing: true,
        forced: false,
    };
    run(&mut governor, &mut trace, load, 2.0);
    for (interval, gpu) in [(120.0, 60.0), (16.7, 11.0), (50.0, 40.0)] {
        trace.now_ms += interval;
        assert_eq!(
            governor.observe(FrameSample {
                now_ms: trace.now_ms,
                gpu_ms: Some(gpu)
            }),
            None
        );
    }
    run(&mut governor, &mut trace, load, 5.0);
    assert!(trace.changes.is_empty(), "{:?}", trace.changes);
}

#[test]
fn a_paused_page_is_not_a_missed_refresh() {
    let mut governor = Governor::new(Quality::Full);
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let load = Load {
        refresh_hz: 60.0,
        factor: 1.0,
        timing: false,
        forced: false,
    };
    for _ in 0..10 {
        run(&mut governor, &mut trace, load, 1.0);
        trace.now_ms += 2000.0;
    }
    assert!(trace.changes.is_empty(), "{:?}", trace.changes);
}

#[test]
fn frames_longer_than_a_pause_still_lower_the_level() {
    for timing in [true, false] {
        let mut governor = Governor::new(Quality::Full);
        let mut trace = Trace::default();
        first_frame(&mut governor, &mut trace);
        let load = Load {
            refresh_hz: 60.0,
            factor: 70.0,
            timing,
            forced: false,
        };
        run(&mut governor, &mut trace, load, 20.0);
        assert_eq!(
            governor.level(),
            Quality::Minimum,
            "{timing}: {:?}",
            trace.changes
        );
    }
}

#[test]
fn a_rate_the_lowest_level_cannot_reach_gives_way_to_the_one_it_holds() {
    let mut governor = Governor::new(Quality::Full);
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let fast = Load {
        refresh_hz: 120.0,
        factor: 0.2,
        timing: true,
        forced: false,
    };
    run(&mut governor, &mut trace, fast, 2.0);
    assert!((governor.state().refresh_hz - 120.0).abs() < 0.5);
    let slowed = Load {
        refresh_hz: 60.0,
        factor: 1.75,
        ..fast
    };
    run(&mut governor, &mut trace, slowed, 30.0);
    assert!((governor.state().refresh_hz - 60.0).abs() < 0.5);
    assert_eq!(governor.level(), Quality::Medium, "{:?}", trace.changes);
    let settled = trace.now_ms;
    run(&mut governor, &mut trace, slowed, 60.0);
    assert_eq!(trace.changes_after(settled), 0, "{:?}", trace.changes);
}

#[test]
fn a_level_never_measured_is_tried_once_things_are_calm() {
    let mut governor = Governor::new(Quality::Low);
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let load = Load {
        refresh_hz: 60.0,
        factor: 2.1,
        timing: true,
        forced: false,
    };
    run(&mut governor, &mut trace, load, 9.0);
    assert!(trace.changes.is_empty(), "{:?}", trace.changes);
    run(&mut governor, &mut trace, load, 6.0);
    assert_eq!(governor.level(), Quality::Medium, "{:?}", trace.changes);
}

#[test]
fn a_lone_late_frame_does_not_hold_a_level_down() {
    let mut governor = Governor::new(Quality::Low);
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let load = Load {
        refresh_hz: 60.0,
        factor: 2.1,
        timing: true,
        forced: false,
    };
    for _ in 0..5 {
        run(&mut governor, &mut trace, load, 3.0);
        trace.now_ms += 1000.0 / 30.0;
        governor.observe(FrameSample {
            now_ms: trace.now_ms,
            gpu_ms: Some(14.7),
        });
    }
    assert_eq!(governor.level(), Quality::Medium, "{:?}", trace.changes);
}

#[test]
fn a_gpu_over_its_budget_keeps_a_level_that_misses_no_refresh() {
    let mut governor = Governor::new(Quality::Medium);
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let steady = Load {
        refresh_hz: 60.0,
        factor: 13.5 / COSTS[Quality::Medium.index()],
        timing: true,
        forced: false,
    };
    run(&mut governor, &mut trace, steady, 60.0);
    let levels: Vec<Quality> = trace.changes.iter().map(|(_, level)| *level).collect();
    assert_eq!(levels, [Quality::High, Quality::Medium]);
    for _ in 0..2 {
        trace.now_ms += 1000.0 / 30.0;
        governor.observe(FrameSample {
            now_ms: trace.now_ms,
            gpu_ms: Some(13.5),
        });
    }
    assert_eq!(governor.level(), Quality::Low);
}

#[test]
fn climbs_back_over_short_bursts_of_motion_between_rests() {
    let mut governor = Governor::new(Quality::Full);
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let heavy = Load {
        refresh_hz: 60.0,
        factor: 2.8,
        timing: true,
        forced: false,
    };
    run(&mut governor, &mut trace, heavy, 10.0);
    assert_eq!(governor.level(), Quality::Minimum);
    let light = Load {
        factor: 1.0,
        ..heavy
    };
    for _ in 0..20 {
        run(&mut governor, &mut trace, light, 0.8);
        governor.rest();
        trace.now_ms += 5_000.0;
    }
    assert_eq!(governor.level(), Quality::Full, "{:?}", trace.changes);
}

#[test]
fn failed_probes_back_off() {
    let cases = [
        (1.5, false, Quality::High, Quality::Full),
        (2.8, true, Quality::Minimum, Quality::Low),
    ];
    for (factor, timing, settled, probed) in cases {
        let mut governor = Governor::new(Quality::Full);
        let mut trace = Trace::default();
        first_frame(&mut governor, &mut trace);
        let load = Load {
            refresh_hz: 60.0,
            factor,
            timing,
            forced: false,
        };
        run(&mut governor, &mut trace, load, 300.0);
        let probes: Vec<f64> = trace
            .changes
            .iter()
            .filter(|(at, level)| *level == probed && *at > 5000.0)
            .map(|(at, _)| *at)
            .collect();
        assert!((2..=5).contains(&probes.len()), "{timing}: {probes:?}");
        let gaps: Vec<f64> = probes.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            gaps.iter().all(|gap| *gap >= 20_000.0)
                && gaps.windows(2).all(|pair| pair[1] > pair[0]),
            "{timing}: {gaps:?}"
        );
        assert_eq!(governor.level(), settled);
    }
}

#[test]
fn a_pinned_level_never_moves() {
    let mut governor = Governor::new(Quality::Full);
    assert_eq!(
        governor.set_mode(QualityMode::Pinned(Quality::Low)),
        Quality::Low
    );
    let mut trace = Trace::default();
    first_frame(&mut governor, &mut trace);
    let load = Load {
        refresh_hz: 60.0,
        factor: 4.0,
        timing: true,
        forced: false,
    };
    run(&mut governor, &mut trace, load, 10.0);
    assert_eq!(trace.changes, []);
    assert_eq!(governor.level(), Quality::Low);
    assert_eq!(governor.state().mode, QualityMode::Pinned(Quality::Low));
}
