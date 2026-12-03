import base64
import io
import unittest

import numpy as np
from PIL import Image, ImageChops, ImageColor

from studio.survey import _SECTION_COLORS, plate, plate_series, section_series


def field(values):
    return base64.b64encode(np.asarray(values, dtype="<f4").tobytes()).decode("ascii")


def flat_survey(size=11):
    return dict(model="workbench", recipe={"passes": []}, origin=[0, 0],
                width=size, height=size, pitch=10, elevation=field([18]*(size*size)),
                cover=base64.b64encode(bytes(size*size*4)).decode("ascii"))


def pixels(encoded):
    return Image.open(io.BytesIO(encoded)).convert("RGB")


class RegisteredSurveyTests(unittest.TestCase):
    def test_subcell_cut_and_fill_are_visible_in_terrain_and_earthwork_section(self):
        baseline = flat_survey(5)
        worked = dict(baseline, terrain_detail=field([
            12, 0, 0, 4, 10, 15, 0,
            12, 6, 0, 10, 10, 21, 0,
        ]))
        pair = plate_series([baseline, worked], exaggeration=1.0)
        self.assertIsNotNone(ImageChops.difference(*map(pixels, pair)).getbbox())
        before, after = map(pixels, section_series([baseline,worked],z=25,x_bounds=(15,35),earthworks=True))
        for color in ("#bb775b","#779976"):
            rgb = ImageColor.getrgb(color)
            self.assertFalse(np.any(np.all(np.asarray(before)[98:540,86:1060]==rgb,axis=2)))
            self.assertTrue(np.any(np.all(np.asarray(after)[98:540,86:1060]==rgb,axis=2)))

    def test_parent_cell_grading_uses_the_same_native_surface_for_all_stages(self):
        baseline = dict(flat_survey(5),elevation=field(np.tile(np.arange(5)+18.,5)))
        graded = dict(baseline,budgets=[{"kind":"farm","structures_started":1,"moved_m3":8.}])
        first, last = plate_series([baseline,graded])
        self.assertEqual(first,last)
        self.assertNotEqual(first,plate(baseline))
        self.assertEqual(last,plate(graded))
        self.assertEqual(last,plate(dict(baseline,strokes_applied=graded["budgets"])))

    def test_tall_centre_keeps_unchanged_terrain_registered(self):
        before = flat_survey()
        height = np.full((11,11), 18)
        height[5,5] = 150
        after = dict(before, elevation=field(height))
        pair = plate_series([before, after])
        self.assertEqual(pair, list(reversed(plate_series([after, before]))))
        self.assertNotEqual(pair[0], plate(before))
        diff = ImageChops.difference(*map(pixels, pair)).getbbox()
        self.assertIsNotNone(diff)
        left, top, right, bottom = diff
        self.assertGreater(bottom-top, 120)
        self.assertLess(right-left, 270)
        with self.assertRaisesRegex(ValueError, "grids differ"):
            plate_series([before, dict(after, origin=[1, 0])])

    def test_section_preserves_stacked_subcell_cavities_and_actual_wet_width(self):
        before = flat_survey(5)
        cell = 12
        after = dict(before, terrain_detail=field([cell, 2, 3, 5, 7, 18, 2, 2, 5, 9, 14]),
                     water_detail=field([cell, 3, 3, 4, 7, 2, 4, 0]))
        pair = section_series([before, after], z=25, x_bounds=(20,30))
        self.assertEqual(pair, list(reversed(section_series([after, before], z=25, x_bounds=(20,30)))))
        initial, final = map(pixels, pair)
        diff = ImageChops.difference(initial, final).getbbox()
        self.assertIsNotNone(diff)
        left, top, right, bottom = diff
        colors = {ImageColor.getrgb(color): label for label, color in _SECTION_COLORS.items()}
        def intervals(x):
            runs = []
            for y in range(top,bottom):
                label = colors[final.getpixel((x,y))]
                if not runs or runs[-1] != label:
                    runs.append(label)
            return runs
        self.assertEqual(intervals((left+right)//2), ["air","rock","air","water"])
        self.assertEqual(intervals(left+2), ["air","rock","air"])
        outside = section_series([before, after], z=27, x_bounds=(20,30))
        self.assertEqual(outside[0], outside[1])

    def test_subsea_elevation_stays_dry_until_the_native_survey_reports_water(self):
        dry = dict(flat_survey(5), elevation=field([-12]*25), water=field([0]*25))
        wet = dict(dry, water=field([6]*25))
        dry_image, wet_image = map(pixels, section_series([dry, wet], z=25))
        water = ImageColor.getrgb(_SECTION_COLORS["water"])
        def wet_pixels(image):
            # Only the plot contains measured water. The legend always shows its swatch.
            plot = np.asarray(image)[97:541,85:1060]
            return np.count_nonzero(np.all(plot == water, axis=2))
        self.assertEqual(wet_pixels(dry_image), 0)
        self.assertGreater(wet_pixels(wet_image), 1000)
