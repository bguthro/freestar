use super::*;

static BOUNDS: [f64; 2] = [0.5, 1.0];

#[test]
fn render_is_prometheus_text() {
    let r = Registry::new();
    let c = r.counter("freestar_x_total", "Things.", &[("result", "stacked")]);
    c.inc();
    c.add(2);
    r.gauge("freestar_g", "A gauge.", &[]).set(2.5);
    let h = r.histogram("freestar_t_seconds", "Time.", &[("stage", "solve")], &BOUNDS);
    for v in [0.25, 0.75, 4.0] {
        h.observe(v);
    }
    let want = "# HELP freestar_x_total Things.\n# TYPE freestar_x_total counter\nfreestar_x_total{result=\"stacked\"} 3\n\
# HELP freestar_g A gauge.\n# TYPE freestar_g gauge\nfreestar_g 2.5\n\
# HELP freestar_t_seconds Time.\n# TYPE freestar_t_seconds histogram\n\
freestar_t_seconds_bucket{stage=\"solve\",le=\"0.5\"} 1\nfreestar_t_seconds_bucket{stage=\"solve\",le=\"1\"} 2\n\
freestar_t_seconds_bucket{stage=\"solve\",le=\"+Inf\"} 3\nfreestar_t_seconds_sum{stage=\"solve\"} 5\nfreestar_t_seconds_count{stage=\"solve\"} 3\n";
    assert_eq!(r.render(), want);
}

#[test]
fn label_values_are_escaped_and_one_help_covers_every_label_set() {
    let r = Registry::new();
    r.counter("freestar_y_total", "Y.", &[("reason", "a\"b\\c\nd")]).inc();
    r.counter("freestar_y_total", "Y.", &[("reason", "other")]).inc();
    let text = r.render();
    assert!(text.contains("freestar_y_total{reason=\"a\\\"b\\\\c\\nd\"} 1"), "{text}");
    assert_eq!(text.matches("# TYPE freestar_y_total").count(), 1);
}

#[test]
fn the_same_name_and_labels_share_one_series() {
    let r = Registry::new();
    r.counter("freestar_z_total", "Z.", &[("a", "1")]).inc();
    r.counter("freestar_z_total", "Z.", &[("a", "1")]).inc();
    assert!(r.render().contains("freestar_z_total{a=\"1\"} 2"));
}

#[test]
fn only_a_name_from_the_fixed_set_reaches_a_span() {
    const SET: &[&str] = &["scope_goto", "test_connection"];
    assert_eq!(crate::known("scope_goto", SET), "scope_goto");
    assert_eq!(crate::known("scope_goto ", SET), "other");
    assert_eq!(crate::known("anything a client typed", SET), "other");
    assert_eq!(crate::known("", SET), "other");
}

#[test]
fn a_value_that_is_not_a_number_is_not_observed() {
    let r = Registry::new();
    let h = r.histogram("freestar_n_seconds", "N.", &[], &BOUNDS);
    h.observe(f64::NAN);
    h.observe(f64::INFINITY);
    assert!(r.render().contains("freestar_n_seconds_sum 0\nfreestar_n_seconds_count 0"), "{}", r.render());
}
