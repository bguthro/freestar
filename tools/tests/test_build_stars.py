"""The star table the album's labels use, made from the HYG database."""
from solver import build_stars


def star(**k):
    return {"id": "1", "proper": "", "bayer": "", "flam": "", "con": "Ori", "ra": "5.0", "dec": "-5.0", "mag": "3.0", **k}


def test_a_star_is_named_as_stock_writes_it_and_converted_to_degrees():
    rows = build_stars.table([star(proper="Hatysa", bayer="Iot", flam="44", ra="5.590551", dec="-5.909901", mag="2.75")])
    assert rows == [("Hatysa", "ι Ori / 44 Ori", "83.85826", "-5.90990", "2.75")]


def test_a_numbered_bayer_letter_and_a_flamsteed_number_alone():
    rows = build_stars.table([star(bayer="The-1", flam="41", mag="5.0"), star(flam="45", mag="5.2")])
    assert [r[1] for r in rows] == ["θ1 Ori / 41 Ori", "45 Ori"]


def test_faint_unnamed_and_the_sun_are_left_out_and_the_brightest_of_a_name_is_kept():
    rows = build_stars.table([
        star(id="0", proper="Sol", mag="-26.7"),
        star(flam="1", mag="7.1"),
        star(),  # no name at all
        star(bayer="The-1", flam="41", mag="6.7", ra="6.0"),
        star(bayer="The-1", flam="41", mag="5.0"),
    ])
    assert [(r[1], r[4]) for r in rows] == [("θ1 Ori / 41 Ori", "5.00")]
