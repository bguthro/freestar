"""The imager's hard-coded requests, classified by who answers them (tools/research/imager_requests.py)."""
from research import imager_requests as ir


def test_destination_tells_guider_from_imager_and_catalogued_from_not():
    assert ir.destination("dither", {"dither"}, {"dither"}) == "guider (catalogued)"
    assert ir.destination("get_setting", {"get_setting"}, set()) == "guider (NOT in catalog)"
    assert ir.destination("open_camera", set(), set()) == "imager or elsewhere"
    # a name the guider does not register is never "guider", even when the catalog has it
    assert ir.destination("flip_calibration", set(), {"flip_calibration"}) == "imager or elsewhere"


def test_request_templates_keeps_the_first_template_seen_for_each_name():
    lines = [
        '{"id":1,"method":"scope_park"}',
        '{"method":"scope_park","params":[1],"id":2}',
        '[{"method":"open_camera","params":["%s"]}]',
    ]
    t = ir.request_templates(lines)
    assert set(t) == {"scope_park", "open_camera"}
    assert t["scope_park"] == '{"id":1,"method":"scope_park"}'


def test_render_has_one_row_per_name_and_names_the_inputs():
    rows = [
        {"name": "dither", "template": '{"method": "dither"}', "destination": "guider (catalogued)", "card": "guider"},
        {"name": "open_camera", "template": '{"method":"open_camera"}', "destination": "imager or elsewhere", "card": "control"},
        {"name": "get_fov", "template": '{"method":"get_fov"}', "destination": "imager or elsewhere", "card": "none"},
    ]
    md = cu = ir.render(rows, {"imager": "zwoair_imager (sha256 00134ab9fc29296b)"})
    assert "00134ab9fc29296b" in md
    assert md.count("\n| `") == 3
    assert "| `get_fov` |" in md and "none" in md
    assert "# The imager's hard-coded requests" in md
