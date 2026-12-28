// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn sep(a: (f64, f64), b: (f64, f64)) -> f64 {
    freestar_sun::separation((a.0 * 15.0, a.1), (b.0 * 15.0, b.1))
}

#[test]
fn a_mosaic_is_on_only_as_the_firmware_enables_it() {
    let p = |s: f64, a: f64| parse(&json!({"mosaic": {"scale": s, "angle": a, "star_map_angle": 0}}));
    assert_eq!(p(2.0, 0.0), Some(Mosaic { scale: 2.0, angle: 0.0 }));
    assert_eq!(p(1.0, 0.0), None, "scale 1, angle 0 is no mosaic (every run before 2026-12-21 sent it)");
    assert_eq!(p(1.01, 0.1), None);
    assert!(p(1.0, 30.0).is_some(), "a turned canvas of one frame is a mosaic");
    assert_eq!(parse(&json!({"mosaic": {"scale": 2.0}})), None, "no angle: the firmware gives 102");
    assert_eq!(parse(&json!({})), None);
}

#[test]
fn the_lattice_sizes_for_scale_one_and_a_half_and_two() {
    let m = |s| Mosaic { scale: s, angle: 0.0 };
    // 2 across the 1.08 degree canvas, 4 down the 1.91
    assert_eq!(centers(1.0, 10.0, &m(1.5)).len(), 8);
    // 3 across the 1.43 degree canvas, 5 down the 2.55
    assert_eq!(centers(1.0, 10.0, &m(2.0)).len(), 15);
}

#[test]
fn a_canvas_of_one_frame_turned_is_a_single_center_on_the_target() {
    let c = centers(5.0, 20.0, &Mosaic { scale: 1.0, angle: 30.0 });
    assert_eq!(c.len(), 1);
    assert!(sep(c[0], (5.0, 20.0)) < 1e-6);
}

/// The share of the canvas no frame covers, at the worst field rotation of the alt-az mount (equator, canvas axes along east and north).
fn worst_uncovered(scale: f64) -> f64 {
    let centers: Vec<(f64, f64)> = centers(10.0, 0.0, &Mosaic { scale, angle: 0.0 }).iter().map(|p| ((p.0 - 10.0) * 15.0, p.1)).collect();
    let (nx, ny) = (60, 100);
    let cover = |turn: u32| {
        let (sin, cos) = f64::from(turn).to_radians().sin_cos();
        let missed = (0..nx * ny)
            .filter(|i| {
                let x = FRAME_W_DEG * scale * ((f64::from(i % nx) + 0.5) / f64::from(nx) - 0.5);
                let y = FRAME_H_DEG * scale * ((f64::from(i / nx) + 0.5) / f64::from(ny) - 0.5);
                !centers.iter().any(|(u, v)| {
                    let (dx, dy) = (x - u, y - v);
                    (dx * cos + dy * sin).abs() <= FRAME_W_DEG / 2.0 && (dy * cos - dx * sin).abs() <= FRAME_H_DEG / 2.0
                })
            })
            .count();
        missed as f64 / f64::from(nx * ny)
    };
    (0..180).step_by(3).map(cover).fold(0.0, f64::max)
}

#[test]
fn the_canvas_corners_are_covered_whatever_the_field_rotation() {
    for scale in [1.1, 1.25, 1.4, 1.5, 1.6, 1.75, 2.0] {
        let worst = worst_uncovered(scale);
        assert!(worst < 0.005, "scale {scale}: {:.1} percent uncovered", worst * 100.0);
    }
}

#[test]
fn the_centers_stay_near_the_canvas_and_are_never_further_apart_than_the_pitch() {
    let m = Mosaic { scale: 2.0, angle: 0.0 };
    let c = centers(10.0, 0.0, &m);
    for p in &c {
        // north-south extent: half the canvas minus the disk plus at most half a pitch of slack, east-west likewise (at the equator the offsets are the degrees)
        assert!((p.1).abs() <= FRAME_H_DEG * 2.0 / 2.0 - DISK_RADIUS + PITCH / 2.0 + 1e-6, "{p:?}");
        assert!(((p.0 - 10.0) * 15.0).abs() <= FRAME_W_DEG * 2.0 / 2.0 - DISK_RADIUS + PITCH / 2.0 + 1e-6, "{p:?}");
    }
    for pair in c.windows(2) {
        assert!(sep(pair[0], pair[1]) <= PITCH + 1e-6, "neighbours in the visit order are within a pitch: {:?}", pair);
    }
}

#[test]
fn the_visit_order_is_a_serpentine_down_the_canvas() {
    let c = centers(10.0, 0.0, &Mosaic { scale: 2.0, angle: 0.0 });
    // three centers a row; the second row runs back the way the first came (RA decreases then increases)
    assert!(c[0].0 < c[1].0 && c[1].0 < c[2].0, "row 1 goes one way");
    assert!(c[3].0 > c[4].0 && c[4].0 > c[5].0, "row 2 comes back");
    assert!((c[0].1 - c[2].1).abs() < 1e-9 && c[3].1 > c[0].1, "a row keeps its declination, the next is further north");
}

#[test]
fn turning_the_canvas_by_a_quarter_puts_its_long_side_along_east_west() {
    let c = centers(10.0, 0.0, &Mosaic { scale: 2.0, angle: 90.0 });
    let ras: Vec<f64> = c.iter().map(|p| (p.0 - 10.0) * 15.0).collect();
    let decs: Vec<f64> = c.iter().map(|p| p.1).collect();
    let spread = |v: &[f64]| v.iter().cloned().fold(f64::MIN, f64::max) - v.iter().cloned().fold(f64::MAX, f64::min);
    assert!(spread(&ras) > 1.5 && spread(&decs) < 1.0, "east-west {} north-south {}", spread(&ras), spread(&decs));
}

#[test]
fn right_ascension_wraps_across_the_zero_hour() {
    for p in centers(23.99, 10.0, &Mosaic { scale: 2.0, angle: 0.0 }) {
        assert!((0.0..24.0).contains(&p.0), "{p:?}");
    }
}

fn view_start(mosaic: Value) -> Value {
    json!({"id": 7, "method": "iscope_start_view", "params": {"mode": "star", "target_ra_dec": [0.7123, 41.2692], "target_name": "Andromeda", "lp_filter": false, "mosaic": mosaic}})
}

#[test]
fn a_mosaic_view_start_becomes_a_plan_of_its_centers() {
    let request = plan_request(&view_start(json!({"scale": 2.0, "angle": 0.0, "star_map_angle": 0})), &|| None).unwrap();
    assert_eq!((request["method"].as_str(), request["id"].as_i64()), (Some("set_view_plan"), Some(7)));
    let plan = crate::plan::parse(&request["params"]).unwrap();
    assert_eq!(plan.items.len(), 15);
    assert_eq!(plan.mosaic.as_deref(), Some("Andromeda"));
    assert!(!plan.go_home && !plan.target_af);
    let first = &plan.items[0];
    assert_eq!((first.name.as_str(), first.exposure_ms), ("Andromeda_tile_0", 10_000));
    assert_eq!(plan.items[14].name, "Andromeda_tile_14");
    // a window that is always open, and a stack that ends after the frames of a center (plus two for a slow start or a dropped frame)
    assert_eq!(crate::plan::window(first, 3 * 3600), crate::plan::Window::Open(2 * 86_400 - 3 * 3600));
    assert_eq!(first.stack_cap, Some(std::time::Duration::from_secs(60)));
    let centers = centers(0.7123, 41.2692, &Mosaic { scale: 2.0, angle: 0.0 });
    for (item, c) in plan.items.iter().zip(&centers) {
        assert_eq!(item.params["target_ra_dec"], json!([c.0, c.1]));
    }
}

#[test]
fn a_view_start_that_is_no_mosaic_makes_no_plan() {
    assert!(plan_request(&view_start(json!({"scale": 1.0, "angle": 0.0})), &|| None).is_none());
    let mut no_mosaic = view_start(json!(null));
    no_mosaic["params"].as_object_mut().unwrap().remove("mosaic");
    assert!(plan_request(&no_mosaic, &|| None).is_none());
    // the live view with no target, a scenery view and other methods are left alone
    let mut sky = view_start(json!({"scale": 2.0, "angle": 0.0}));
    sky["params"]["target_ra_dec"] = json!([-1, -1]);
    assert!(plan_request(&sky, &|| None).is_none());
    let mut scenery = view_start(json!({"scale": 2.0, "angle": 0.0}));
    scenery["params"]["mode"] = json!("scenery");
    assert!(plan_request(&scenery, &|| None).is_none());
    assert!(plan_request(&json!({"id": 1, "method": "iscope_start_stack", "params": {}}), &|| None).is_none());
}

#[test]
fn a_name_the_app_leaves_out_is_mosaic() {
    let mut r = view_start(json!({"scale": 1.5, "angle": 10.0}));
    r["params"].as_object_mut().unwrap().remove("target_name");
    let plan = crate::plan::parse(&plan_request(&r, &|| None).unwrap()["params"]).unwrap();
    assert_eq!(plan.mosaic.as_deref(), Some("Mosaic"));
}

#[test]
fn a_scale_beyond_the_apps_range_is_the_apps_largest_and_a_bad_number_is_no_mosaic() {
    // the app offers 1.0 to 2.0; a request of 50 would plan thousands of centers
    let big = parse(&json!({"mosaic": {"scale": 50.0, "angle": 0.0}})).unwrap();
    assert_eq!(big.scale, 2.0);
    assert_eq!(centers(1.0, 10.0, &big).len(), 15);
    assert_eq!(parse(&json!({"mosaic": {"scale": -3.0, "angle": 0.0}})).unwrap().scale, 2.0);
    assert_eq!(parse(&json!({"mosaic": {"scale": 1e308, "angle": 0.0}})).unwrap().scale, 2.0);
    assert!(parse(&json!({"mosaic": {"scale": 2.0, "angle": f64::NAN}})).is_none() || parse(&json!({"mosaic": {"scale": 2.0, "angle": null}})).is_none());
}

#[test]
fn a_mosaic_stacks_at_the_apps_exposure_setting() {
    let r = view_start(json!({"scale": 2.0, "angle": 0.0}));
    let first = |ms: u64| {
        let plan = crate::plan::parse(&plan_request(&r, &|| Some(ms)).unwrap()["params"]).unwrap();
        (plan.items[0].exposure_ms, plan.items[0].stack_cap.unwrap().as_secs())
    };
    assert_eq!(first(20_000), (20_000, 120));
    // a setting that is no exposure is not taken
    assert_eq!(first(0), (10_000, 60));
    assert_eq!(first(700_000), (10_000, 60));
    // the setting is asked for only when there is a mosaic to plan
    let none = view_start(json!({"scale": 1.0, "angle": 0.0}));
    assert!(plan_request(&none, &|| panic!("asked")).is_none());
}
