//! The theme colour: prism_ui `lib/color.dart:seededColorScheme` (cae9a43,
//! the submodule FlClash v0.9.5 pins) for the roles this app's palette
//! takes from it, on a port of prism_ui's `lib/hct` (itself Google's
//! material_color_utilities, Apache-2.0): `color_math.dart`,
//! `viewing_conditions.dart`, `hct.dart`, `hct_solver.dart`,
//! `tonal_palette.dart`, and from `dynamic_scheme.dart`,
//! `dynamic_color.dart` and `material_dynamic_colors.dart` what the primary
//! roles need. The lib/hct code is Copyright 2021 Google LLC, Apache-2.0
//! (material_color_utilities); see licenses/README.md.
//!
//! The app uses the primary roles, neutral surfaces and, as of v0.9.6
//! (Prism be311026), four glyph fills for leading badges.
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// prism_ui `ColorStyle`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColorStyle {
    #[default]
    Vivid,
    Tinted,
    Soft,
    Monochrome,
}

impl ColorStyle {
    pub const ALL: [ColorStyle; 4] = [ColorStyle::Vivid, ColorStyle::Tinted, ColorStyle::Soft, ColorStyle::Monochrome];

    /// common/l10n_labels.dart (zh).
    pub fn label(self) -> &'static str {
        match self {
            ColorStyle::Vivid => "鲜明",
            ColorStyle::Tinted => "氛围",
            ColorStyle::Soft => "柔和",
            ColorStyle::Monochrome => "单色",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            ColorStyle::Vivid => "vivid",
            ColorStyle::Tinted => "tinted",
            ColorStyle::Soft => "soft",
            ColorStyle::Monochrome => "monochrome",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// models/config.dart:_readColorStyle: older names still load.
    pub fn read(key: &str) -> Self {
        match key {
            "monochrome" => ColorStyle::Monochrome,
            "tonalSpot" | "neutral" => ColorStyle::Soft,
            other => Self::from_key(other).unwrap_or_default(),
        }
    }
}

// ---- color_math.dart ----

const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.41233895, 0.35762064, 0.18051042],
    [0.2126, 0.7152, 0.0722],
    [0.01932141, 0.11916382, 0.95034478],
];
const WHITE_POINT_D65: [f64; 3] = [95.047, 100.0, 108.883];

fn argb_from_rgb(r: u32, g: u32, b: u32) -> u32 {
    255 << 24 | (r & 255) << 16 | (g & 255) << 8 | b & 255
}

fn argb_from_linrgb(linrgb: [f64; 3]) -> u32 {
    argb_from_rgb(delinearized(linrgb[0]), delinearized(linrgb[1]), delinearized(linrgb[2]))
}

fn channels(argb: u32) -> [u32; 3] {
    [argb >> 16 & 255, argb >> 8 & 255, argb & 255]
}

fn matrix_multiply(row: [f64; 3], m: &[[f64; 3]; 3]) -> [f64; 3] {
    [
        row[0] * m[0][0] + row[1] * m[0][1] + row[2] * m[0][2],
        row[0] * m[1][0] + row[1] * m[1][1] + row[2] * m[1][2],
        row[0] * m[2][0] + row[1] * m[2][1] + row[2] * m[2][2],
    ]
}

fn xyz_from_argb(argb: u32) -> [f64; 3] {
    let [r, g, b] = channels(argb);
    matrix_multiply([linearized(r), linearized(g), linearized(b)], &SRGB_TO_XYZ)
}

fn argb_from_lstar(lstar: f64) -> u32 {
    let c = delinearized(y_from_lstar(lstar));
    argb_from_rgb(c, c, c)
}

fn lstar_from_argb(argb: u32) -> f64 {
    116.0 * lab_f(xyz_from_argb(argb)[1] / 100.0) - 16.0
}

fn y_from_lstar(lstar: f64) -> f64 {
    100.0 * lab_invf((lstar + 16.0) / 116.0)
}

fn lstar_from_y(y: f64) -> f64 {
    lab_f(y / 100.0) * 116.0 - 16.0
}

fn linearized(component: u32) -> f64 {
    let normalized = component as f64 / 255.0;
    if normalized <= 0.040449936 {
        normalized / 12.92 * 100.0
    } else {
        ((normalized + 0.055) / 1.055).powf(2.4) * 100.0
    }
}

fn delinearized(component: f64) -> u32 {
    let normalized = component / 100.0;
    let d = if normalized <= 0.0031308 { normalized * 12.92 } else { 1.055 * normalized.powf(1.0 / 2.4) - 0.055 };
    (d * 255.0).round().clamp(0.0, 255.0) as u32
}

fn lab_f(t: f64) -> f64 {
    let e = 216.0 / 24389.0;
    let kappa = 24389.0 / 27.0;
    if t > e {
        t.powf(1.0 / 3.0)
    } else {
        (kappa * t + 16.0) / 116.0
    }
}

fn lab_invf(ft: f64) -> f64 {
    let e = 216.0 / 24389.0;
    let kappa = 24389.0 / 27.0;
    let ft3 = ft * ft * ft;
    if ft3 > e {
        ft3
    } else {
        (116.0 * ft - 16.0) / kappa
    }
}

fn signum(x: f64) -> f64 {
    if x < 0.0 {
        -1.0
    } else if x == 0.0 {
        0.0
    } else {
        1.0
    }
}

fn sanitize_degrees(degrees: f64) -> f64 {
    degrees.rem_euclid(360.0)
}

// ---- viewing_conditions.dart ----

struct ViewingConditions {
    n: f64,
    aw: f64,
    nbb: f64,
    ncb: f64,
    c: f64,
    nc: f64,
    rgb_d: [f64; 3],
    fl: f64,
    z: f64,
}

fn srgb() -> &'static ViewingConditions {
    static VC: std::sync::OnceLock<ViewingConditions> = std::sync::OnceLock::new();
    VC.get_or_init(|| {
        let xyz = WHITE_POINT_D65;
        let adapting_luminance = 200.0 / PI * y_from_lstar(50.0) / 100.0;
        let background_lstar = 50.0;
        let surround = 2.0;
        let r_w = xyz[0] * 0.401288 + xyz[1] * 0.650173 + xyz[2] * -0.051461;
        let g_w = xyz[0] * -0.250268 + xyz[1] * 1.204414 + xyz[2] * 0.045854;
        let b_w = xyz[0] * -0.002079 + xyz[1] * 0.048952 + xyz[2] * 0.953127;
        let f = 0.8 + surround / 10.0;
        let lerp = |a: f64, b: f64, t: f64| (1.0 - t) * a + t * b;
        let c = if f >= 0.9 { lerp(0.59, 0.69, (f - 0.9) * 10.0) } else { lerp(0.525, 0.59, (f - 0.8) * 10.0) };
        let d = (f * (1.0 - (1.0 / 3.6) * ((-adapting_luminance - 42.0) / 92.0).exp())).clamp(0.0, 1.0);
        let rgb_d = [d * (100.0 / r_w) + 1.0 - d, d * (100.0 / g_w) + 1.0 - d, d * (100.0 / b_w) + 1.0 - d];
        let k = 1.0 / (5.0 * adapting_luminance + 1.0);
        let k4 = k * k * k * k;
        let k4f = 1.0 - k4;
        let fl = k4 * adapting_luminance + 0.1 * k4f * k4f * (5.0 * adapting_luminance).powf(1.0 / 3.0);
        let n = y_from_lstar(background_lstar) / xyz[1];
        let z = 1.48 + n.sqrt();
        let nbb = 0.725 / n.powf(0.2);
        let factors = [
            (fl * rgb_d[0] * r_w / 100.0).powf(0.42),
            (fl * rgb_d[1] * g_w / 100.0).powf(0.42),
            (fl * rgb_d[2] * b_w / 100.0).powf(0.42),
        ];
        let rgb_a = factors.map(|f| 400.0 * f / (f + 27.13));
        let aw = (40.0 * rgb_a[0] + 20.0 * rgb_a[1] + rgb_a[2]) / 20.0 * nbb;
        ViewingConditions { n, aw, nbb, ncb: nbb, c, nc: f, rgb_d, fl, z }
    })
}

// ---- hct.dart ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hct {
    argb: u32,
    pub hue: f64,
    pub chroma: f64,
    pub tone: f64,
}

impl Hct {
    pub fn from_int(argb: u32) -> Self {
        let (hue, chroma) = hue_and_chroma(argb);
        Self { argb, hue, chroma, tone: lstar_from_argb(argb) }
    }

    pub fn from(hue: f64, chroma: f64, tone: f64) -> Self {
        Self::from_int(solve_to_int(hue, chroma, tone))
    }

    pub fn to_int(self) -> u32 {
        self.argb
    }
}

fn hue_and_chroma(argb: u32) -> (f64, f64) {
    let vc = srgb();
    let [x, y, z] = xyz_from_argb(argb);
    let r_c = 0.401288 * x + 0.650173 * y - 0.051461 * z;
    let g_c = -0.250268 * x + 1.204414 * y + 0.045854 * z;
    let b_c = -0.002079 * x + 0.048952 * y + 0.953127 * z;
    let adapt = |d: f64| {
        let af = (vc.fl * d.abs() / 100.0).powf(0.42);
        signum(d) * 400.0 * af / (af + 27.13)
    };
    let r_a = adapt(vc.rgb_d[0] * r_c);
    let g_a = adapt(vc.rgb_d[1] * g_c);
    let b_a = adapt(vc.rgb_d[2] * b_c);
    let a = (11.0 * r_a + -12.0 * g_a + b_a) / 11.0;
    let b = (r_a + g_a - 2.0 * b_a) / 9.0;
    let u = (20.0 * r_a + 20.0 * g_a + 21.0 * b_a) / 20.0;
    let p2 = (40.0 * r_a + 20.0 * g_a + b_a) / 20.0;
    let atan_degrees = b.atan2(a) * 180.0 / PI;
    let hue = if atan_degrees < 0.0 {
        atan_degrees + 360.0
    } else if atan_degrees >= 360.0 {
        atan_degrees - 360.0
    } else {
        atan_degrees
    };
    let ac = p2 * vc.nbb;
    let j = 100.0 * (ac / vc.aw).powf(vc.c * vc.z);
    let hue_prime = if hue < 20.14 { hue + 360.0 } else { hue };
    let e_hue = 0.25 * ((hue_prime * PI / 180.0 + 2.0).cos() + 3.8);
    let p1 = 50000.0 / 13.0 * e_hue * vc.nc * vc.ncb;
    let t = p1 * (a * a + b * b).sqrt() / (u + 0.305);
    let alpha = t.powf(0.9) * (1.64 - 0.29f64.powf(vc.n)).powf(0.73);
    (hue, alpha * (j / 100.0).sqrt())
}

// ---- hct_solver.dart ----

const SCALED_DISCOUNT_FROM_LINRGB: [[f64; 3]; 3] = [
    [0.001200833568784504, 0.002389694492170889, 0.0002795742885861124],
    [0.0005891086651375999, 0.0029785502573438758, 0.0003270666104008398],
    [0.00010146692491640572, 0.0005364214359186694, 0.0032979401770712076],
];
const LINRGB_FROM_SCALED_DISCOUNT: [[f64; 3]; 3] = [
    [1373.2198709594231, -1100.4251190754821, -7.278681089101213],
    [-271.815969077903, 559.6580465940733, -32.46047482791194],
    [1.9622899599665666, -57.173814538844006, 308.7233197812385],
];
const Y_FROM_LINRGB: [f64; 3] = [0.2126, 0.7152, 0.0722];
const CRITICAL_PLANES: [f64; 255] = [
    0.015176349177441876, 0.045529047532325624, 0.07588174588720938, 0.10623444424209313,
    0.13658714259697685, 0.16693984095186062, 0.19729253930674434, 0.2276452376616281,
    0.2579979360165119, 0.28835063437139563, 0.3188300904430532, 0.350925934958123,
    0.3848314933096426, 0.42057480301049466, 0.458183274052838, 0.4976837250274023,
    0.5391024159806381, 0.5824650784040898, 0.6277969426914107, 0.6751227633498623,
    0.7244668422128921, 0.775853049866786, 0.829304845476233, 0.8848452951698498,
    0.942497089126609, 1.0022825574869039, 1.0642236851973577, 1.1283421258858297,
    1.1946592148522128, 1.2631959812511864, 1.3339731595349034, 1.407011200216447,
    1.4823302800086415, 1.5599503113873272, 1.6398909516233677, 1.7221716113234105,
    1.8068114625156377, 1.8938294463134073, 1.9832442801866852, 2.075074464868551,
    2.1693382909216234, 2.2660538449872063, 2.36523901573795, 2.4669114995532007,
    2.5710888059345764, 2.6777882626779785, 2.7870270208169257, 2.898822059350997,
    3.0131901897720907, 3.1301480604002863, 3.2497121605402226, 3.3718988244681087,
    3.4967242352587946, 3.624204428461639, 3.754355295633311, 3.887192587735158,
    4.022731918402185, 4.160988767090289, 4.301978482107941, 4.445716283538092,
    4.592217266055746, 4.741496401646282, 4.893568542229298, 5.048448422192488,
    5.20615066083972, 5.3666897647573375, 5.5300801301023865, 5.696336044816294,
    5.865471690767354, 6.037501145825082, 6.212438385869475, 6.390297286737924,
    6.571091626112461, 6.7548350853498045, 6.941541251256611, 7.131223617812143,
    7.323895587840543, 7.5195704746346665, 7.7182615035334345, 7.919981813454504,
    8.124744458384042, 8.332562408825165, 8.543448553206703, 8.757415699253682,
    8.974476575321063, 9.194643831691977, 9.417930041841839, 9.644347703669503,
    9.873909240696694, 10.106627003236781, 10.342513269534024, 10.58158024687427,
    10.8238400726681, 11.069304815507364, 11.317986476196008, 11.569896988756009,
    11.825048221409341, 12.083451977536606, 12.345119996613247, 12.610063955123938,
    12.878295467455942, 13.149826086772048, 13.42466730586372, 13.702830557985108,
    13.984327217668513, 14.269168601521828, 14.55736596900856, 14.848930523210871,
    15.143873411576273, 15.44220572664832, 15.743938506781891, 16.04908273684337,
    16.35764934889634, 16.66964922287304, 16.985093187232053, 17.30399201960269,
    17.62635644741625, 17.95219714852476, 18.281524751807332, 18.614349837764564,
    18.95068293910138, 19.290534541298456, 19.633915083172692, 19.98083495742689,
    20.331304511189067, 20.685334046541502, 21.042933821039977, 21.404114048223256,
    21.76888489811322, 22.137256497705877, 22.50923893145328, 22.884842241736916,
    23.264076429332462, 23.6469514538663, 24.033477234264016, 24.42366364919083,
    24.817520537484558, 25.21505769858089, 25.61628489293138, 26.021211842414342,
    26.429848230738664, 26.842203703840827, 27.258287870275353, 27.678110301598522,
    28.10168053274597, 28.529008062403893, 28.96010235337422, 29.39497283293396,
    29.83362889318845, 30.276079891419332, 30.722335150426627, 31.172403958865512,
    31.62629557157785, 32.08401920991837, 32.54558406207592, 33.010999283389665,
    33.4802739966603, 33.953417292456834, 34.430438229418264, 34.911345834551085,
    35.39614910352207, 35.88485700094671, 36.37747846067349, 36.87402238606382,
    37.37449765026789, 37.87891309649659, 38.38727753828926, 38.89959975977785,
    39.41588851594697, 39.93615253289054, 40.460400508064545, 40.98864111053629,
    41.520882981230194, 42.05713473317016, 42.597404951718396, 43.141702194811224,
    43.6900349931913, 44.24241185063697, 44.798841244188324, 45.35933162437017,
    45.92389141541209, 46.49252901546552, 47.065252796817916, 47.64207110610409,
    48.22299226451468, 48.808024568002054, 49.3971762874833, 49.9904556690408,
    50.587870934119984, 51.189430279724725, 51.79514187861014, 52.40501387947288,
    53.0190544071392, 53.637271562750364, 54.259673423945976, 54.88626804504493,
    55.517063457223934, 56.15206766869424, 56.79128866487574, 57.43473440856916,
    58.08241284012621, 58.734331877617365, 59.39049941699807, 60.05092333227251,
    60.715611475655585, 61.38457167773311, 62.057811747619894, 62.7353394731159,
    63.417162620860914, 64.10328893648692, 64.79372614476921, 65.48848194977529,
    66.18756403501224, 66.89098006357258, 67.59873767827808, 68.31084450182222,
    69.02730813691093, 69.74813616640164, 70.47333615344107, 71.20291564160104,
    71.93688215501312, 72.67524319850172, 73.41800625771542, 74.16517879925733,
    74.9167682708136, 75.67278210128072, 76.43322770089146, 77.1981124613393,
    77.96744375590167, 78.74122893956174, 79.51947534912904, 80.30219030335869,
    81.08938110306934, 81.88105503125999, 82.67721935322541, 83.4778813166706,
    84.28304815182372, 85.09272707154808, 85.90692527145302, 86.72564993000343,
    87.54890820862819, 88.3767072518277, 89.2090541872801, 90.04595612594655,
    90.88742016217518, 91.73345337380438, 92.58406282226491, 93.43925555268066,
    94.29903859396902, 95.16341895893969, 96.03240364439274, 96.9059996312159,
    97.78421388448044, 98.6670533535366, 99.55452497210776,
];

fn sanitize_radians(angle: f64) -> f64 {
    (angle + PI * 8.0).rem_euclid(PI * 2.0)
}

fn true_delinearized(component: f64) -> f64 {
    let normalized = component / 100.0;
    let d = if normalized <= 0.0031308 { normalized * 12.92 } else { 1.055 * normalized.powf(1.0 / 2.4) - 0.055 };
    d * 255.0
}

fn chromatic_adaptation(component: f64) -> f64 {
    let af = component.abs().powf(0.42);
    signum(component) * 400.0 * af / (af + 27.13)
}

fn hue_of(linrgb: [f64; 3]) -> f64 {
    let sd = matrix_multiply(linrgb, &SCALED_DISCOUNT_FROM_LINRGB);
    let r_a = chromatic_adaptation(sd[0]);
    let g_a = chromatic_adaptation(sd[1]);
    let b_a = chromatic_adaptation(sd[2]);
    let a = (11.0 * r_a + -12.0 * g_a + b_a) / 11.0;
    let b = (r_a + g_a - 2.0 * b_a) / 9.0;
    b.atan2(a)
}

fn are_in_cyclic_order(a: f64, b: f64, c: f64) -> bool {
    sanitize_radians(b - a) < sanitize_radians(c - a)
}

fn set_coordinate(source: [f64; 3], coordinate: f64, target: [f64; 3], axis: usize) -> [f64; 3] {
    let t = (coordinate - source[axis]) / (target[axis] - source[axis]);
    [
        source[0] + (target[0] - source[0]) * t,
        source[1] + (target[1] - source[1]) * t,
        source[2] + (target[2] - source[2]) * t,
    ]
}

fn is_bounded(x: f64) -> bool {
    (0.0..=100.0).contains(&x)
}

fn nth_vertex(y: f64, n: usize) -> [f64; 3] {
    let [k_r, k_g, k_b] = Y_FROM_LINRGB;
    let coord_a = if n % 4 <= 1 { 0.0 } else { 100.0 };
    let coord_b = if n % 2 == 0 { 0.0 } else { 100.0 };
    let none = [-1.0; 3];
    if n < 4 {
        let (g, b) = (coord_a, coord_b);
        let r = (y - g * k_g - b * k_b) / k_r;
        if is_bounded(r) { [r, g, b] } else { none }
    } else if n < 8 {
        let (b, r) = (coord_a, coord_b);
        let g = (y - r * k_r - b * k_b) / k_g;
        if is_bounded(g) { [r, g, b] } else { none }
    } else {
        let (r, g) = (coord_a, coord_b);
        let b = (y - r * k_r - g * k_g) / k_b;
        if is_bounded(b) { [r, g, b] } else { none }
    }
}

fn bisect_to_segment(y: f64, target_hue: f64) -> [[f64; 3]; 2] {
    let mut left = [-1.0; 3];
    let mut right = left;
    let mut left_hue = 0.0;
    let mut right_hue = 0.0;
    let mut initialized = false;
    let mut uncut = true;
    for n in 0..12 {
        let mid = nth_vertex(y, n);
        if mid[0] < 0.0 {
            continue;
        }
        let mid_hue = hue_of(mid);
        if !initialized {
            left = mid;
            right = mid;
            left_hue = mid_hue;
            right_hue = mid_hue;
            initialized = true;
            continue;
        }
        if uncut || are_in_cyclic_order(left_hue, mid_hue, right_hue) {
            uncut = false;
            if are_in_cyclic_order(left_hue, target_hue, mid_hue) {
                right = mid;
                right_hue = mid_hue;
            } else {
                left = mid;
                left_hue = mid_hue;
            }
        }
    }
    [left, right]
}

fn bisect_to_limit(y: f64, target_hue: f64) -> [f64; 3] {
    let [mut left, mut right] = bisect_to_segment(y, target_hue);
    let mut left_hue = hue_of(left);
    for axis in 0..3 {
        if left[axis] != right[axis] {
            let (mut l_plane, mut r_plane);
            if left[axis] < right[axis] {
                l_plane = (true_delinearized(left[axis]) - 0.5).floor() as i64;
                r_plane = (true_delinearized(right[axis]) - 0.5).ceil() as i64;
            } else {
                l_plane = (true_delinearized(left[axis]) - 0.5).ceil() as i64;
                r_plane = (true_delinearized(right[axis]) - 0.5).floor() as i64;
            }
            for _ in 0..8 {
                if (r_plane - l_plane).abs() <= 1 {
                    break;
                }
                let m_plane = ((l_plane + r_plane) as f64 / 2.0).floor() as i64;
                let mid = set_coordinate(left, CRITICAL_PLANES[m_plane as usize], right, axis);
                let mid_hue = hue_of(mid);
                if are_in_cyclic_order(left_hue, target_hue, mid_hue) {
                    right = mid;
                    r_plane = m_plane;
                } else {
                    left = mid;
                    left_hue = mid_hue;
                    l_plane = m_plane;
                }
            }
        }
    }
    [(left[0] + right[0]) / 2.0, (left[1] + right[1]) / 2.0, (left[2] + right[2]) / 2.0]
}

fn inverse_chromatic_adaptation(adapted: f64) -> f64 {
    let abs = adapted.abs();
    let base = (27.13 * abs / (400.0 - abs)).max(0.0);
    signum(adapted) * base.powf(1.0 / 0.42)
}

fn find_result_by_j(hue_radians: f64, chroma: f64, y: f64) -> u32 {
    let mut j = y.sqrt() * 11.0;
    let vc = srgb();
    let t_inner_coeff = 1.0 / (1.64 - 0.29f64.powf(vc.n)).powf(0.73);
    let e_hue = 0.25 * ((hue_radians + 2.0).cos() + 3.8);
    let p1 = e_hue * (50000.0 / 13.0) * vc.nc * vc.ncb;
    let h_sin = hue_radians.sin();
    let h_cos = hue_radians.cos();
    for round in 0..5 {
        let j_normalized = j / 100.0;
        let alpha = if chroma == 0.0 || j == 0.0 { 0.0 } else { chroma / j_normalized.sqrt() };
        let t = (alpha * t_inner_coeff).powf(1.0 / 0.9);
        let ac = vc.aw * j_normalized.powf(1.0 / vc.c / vc.z);
        let p2 = ac / vc.nbb;
        let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * p1 + 11.0 * t * h_cos + 108.0 * t * h_sin);
        let a = gamma * h_cos;
        let b = gamma * h_sin;
        let r_a = (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0;
        let g_a = (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0;
        let b_a = (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0;
        let linrgb = matrix_multiply(
            [inverse_chromatic_adaptation(r_a), inverse_chromatic_adaptation(g_a), inverse_chromatic_adaptation(b_a)],
            &LINRGB_FROM_SCALED_DISCOUNT,
        );
        if linrgb.iter().any(|c| *c < 0.0) {
            return 0;
        }
        let fnj = Y_FROM_LINRGB[0] * linrgb[0] + Y_FROM_LINRGB[1] * linrgb[1] + Y_FROM_LINRGB[2] * linrgb[2];
        if fnj <= 0.0 {
            return 0;
        }
        if round == 4 || (fnj - y).abs() < 0.002 {
            if linrgb.iter().any(|c| *c > 100.01) {
                return 0;
            }
            return argb_from_linrgb(linrgb);
        }
        j -= (fnj - y) * j / (2.0 * fnj);
    }
    0
}

fn solve_to_int(hue_degrees: f64, chroma: f64, lstar: f64) -> u32 {
    if chroma < 0.0001 || !(0.0001..=99.9999).contains(&lstar) {
        return argb_from_lstar(lstar);
    }
    let hue_radians = sanitize_degrees(hue_degrees) / 180.0 * PI;
    let y = y_from_lstar(lstar);
    match find_result_by_j(hue_radians, chroma, y) {
        0 => argb_from_linrgb(bisect_to_limit(y, hue_radians)),
        exact => exact,
    }
}

// ---- tonal_palette.dart ----

#[derive(Clone, Copy, Debug)]
pub struct TonalPalette {
    pub hue: f64,
    pub chroma: f64,
}

impl TonalPalette {
    pub fn of(hue: f64, chroma: f64) -> Self {
        Self { hue, chroma }
    }

    pub fn get(self, tone: f64) -> u32 {
        Hct::from(self.hue, self.chroma, tone).to_int()
    }
}

// ---- dynamic_color.dart: Contrast and the tone rules ----

fn ratio_of_ys(y1: f64, y2: f64) -> f64 {
    let lighter = y1.max(y2);
    let darker = if lighter == y2 { y1 } else { y2 };
    (lighter + 5.0) / (darker + 5.0)
}

fn ratio_of_tones(a: f64, b: f64) -> f64 {
    ratio_of_ys(y_from_lstar(a.clamp(0.0, 100.0)), y_from_lstar(b.clamp(0.0, 100.0)))
}

fn contrast_lighter(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) {
        return -1.0;
    }
    let dark_y = y_from_lstar(tone);
    let light_y = ratio * (dark_y + 5.0) - 5.0;
    let real = ratio_of_ys(light_y, dark_y);
    if real < ratio && (real - ratio).abs() > 0.04 {
        return -1.0;
    }
    let value = lstar_from_y(light_y) + 0.4;
    if !(0.0..=100.0).contains(&value) {
        return -1.0;
    }
    value
}

fn contrast_darker(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) {
        return -1.0;
    }
    let light_y = y_from_lstar(tone);
    let dark_y = (light_y + 5.0) / ratio - 5.0;
    let real = ratio_of_ys(light_y, dark_y);
    if real < ratio && (real - ratio).abs() > 0.04 {
        return -1.0;
    }
    let value = lstar_from_y(dark_y) - 0.4;
    if !(0.0..=100.0).contains(&value) {
        return -1.0;
    }
    value
}

fn tone_prefers_light_foreground(tone: f64) -> bool {
    tone.round() < 60.0
}

/// DynamicColor.foregroundTone.
fn foreground_tone(bg: f64, ratio: f64) -> f64 {
    let lighter = match contrast_lighter(bg, ratio) {
        t if t < 0.0 => 100.0,
        t => t,
    };
    let darker = match contrast_darker(bg, ratio) {
        t if t < 0.0 => 0.0,
        t => t,
    };
    let lighter_ratio = ratio_of_tones(lighter, bg);
    let darker_ratio = ratio_of_tones(darker, bg);
    if tone_prefers_light_foreground(bg) {
        let negligible = (lighter_ratio - darker_ratio).abs() < 0.1 && lighter_ratio < ratio && darker_ratio < ratio;
        if lighter_ratio >= ratio || lighter_ratio >= darker_ratio || negligible {
            lighter
        } else {
            darker
        }
    } else if darker_ratio >= ratio || darker_ratio >= lighter_ratio {
        darker
    } else {
        lighter
    }
}

// ---- dynamic_scheme.dart / material_dynamic_colors.dart: the primary roles ----

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Monochrome,
    TonalSpot,
    Content,
}

struct Scheme {
    source: Hct,
    variant: Variant,
    dark: bool,
    primary: TonalPalette,
}

impl Scheme {
    fn new(source: Hct, style: ColorStyle, dark: bool) -> Self {
        let (variant, primary) = match style {
            ColorStyle::Vivid | ColorStyle::Tinted => (Variant::Content, TonalPalette::of(source.hue, source.chroma)),
            ColorStyle::Soft => (Variant::TonalSpot, TonalPalette::of(source.hue, 36.0)),
            ColorStyle::Monochrome => (Variant::Monochrome, TonalPalette::of(source.hue, 0.0)),
        };
        Self { source, variant, dark, primary }
    }

    /// highestSurface: surfaceBright or surfaceDim, neither of which has a
    /// background to adjust against.
    fn highest_surface_tone(&self) -> f64 {
        if self.dark {
            24.0
        } else {
            87.0
        }
    }

    fn primary_raw(&self) -> f64 {
        match (self.variant, self.dark) {
            (Variant::Monochrome, true) => 100.0,
            (Variant::Monochrome, false) => 0.0,
            (_, true) => 80.0,
            (_, false) => 40.0,
        }
    }

    fn container_raw(&self) -> f64 {
        match (self.variant, self.dark) {
            (Variant::Content, _) => self.source.tone,
            (Variant::Monochrome, true) => 85.0,
            (Variant::Monochrome, false) => 25.0,
            (_, true) => 30.0,
            (_, false) => 90.0,
        }
    }

    /// DynamicColor.getTone of the primaryContainer / primary ToneDeltaPair
    /// (delta 10, nearer, apart): (container, primary).
    fn pair_tones(&self) -> (f64, f64) {
        let bg = self.highest_surface_tone();
        let (delta, expansion) = (10.0, if self.dark { 1.0 } else { -1.0 });
        let at_least = |initial: f64, contrast: f64| {
            if ratio_of_tones(bg, initial) >= contrast {
                initial
            } else {
                foreground_tone(bg, contrast)
            }
        };
        let mut n = at_least(self.container_raw(), 1.0);
        let mut f = at_least(self.primary_raw(), 4.5);
        if (f - n) * expansion < delta {
            f = (n + delta * expansion).clamp(0.0, 100.0);
            if (f - n) * expansion < delta {
                n = (f - delta * expansion).clamp(0.0, 100.0);
            }
        }
        if (50.0..60.0).contains(&n) {
            if expansion > 0.0 {
                n = 60.0;
                f = f.max(n + delta * expansion);
            } else {
                n = 49.0;
                f = f.min(n + delta * expansion);
            }
        } else if (50.0..60.0).contains(&f) {
            f = if expansion > 0.0 { 60.0 } else { 49.0 };
        }
        (n, f)
    }

    fn primary(&self) -> u32 {
        self.primary.get(self.pair_tones().1)
    }

    /// onPrimary: contrast 7 against primary.
    fn on_primary(&self) -> u32 {
        let raw = match (self.variant, self.dark) {
            (Variant::Monochrome, true) => 10.0,
            (Variant::Monochrome, false) => 90.0,
            (_, true) => 20.0,
            (_, false) => 100.0,
        };
        let bg = self.pair_tones().1;
        let tone = if ratio_of_tones(bg, raw) < 7.0 { foreground_tone(bg, 7.0) } else { raw };
        self.primary.get(tone)
    }
}

// ---- color.dart:seededColorScheme ----

const PRIMARY_CONTAINER_CHROMA: f64 = 48.0;
const MIN_ACCENT_TONE: f64 = 35.0;
const MAX_ACCENT_TONE: f64 = 60.0;
const DARK_ACCENT_LIFT: f64 = 3.0;
const MIN_DARK_ACCENT_TONE: f64 = 50.0;
const MAX_DARK_ACCENT_TONE: f64 = 75.0;
const WHITE: u32 = 0xFFFF_FFFF;

/// The primary roles of a seeded scheme, as ARGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accent {
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
}

/// Prism be311026 color.dart _glyphFills, ordered connection/data/settings/system.
/// Each plate is followed by its foreground. Material's error palette hue is 25°.
pub fn glyph_fills(seed: u32, dark: bool, style: ColorStyle, accent: Accent) -> [u32; 8] {
    let seed = Hct::from_int(seed);
    if style == ColorStyle::Monochrome {
        let shift = ((seed.tone - 50.0) / 10.0).clamp(-2.0, 2.0);
        let shade = |light, night| Hct::from(seed.hue, 6.0, (if dark { night } else { light }) + shift).to_int();
        let ink = if dark { 0xff00_0000 } else { WHITE };
        return [shade(12., 95.), ink, shade(29., 82.), ink, shade(45., 69.), ink, shade(58., 56.), ink];
    }
    let main = Hct::from_int(accent.primary);
    let chroma = main.chroma.clamp(32.0, 100.0);
    let ink_tone = if style == ColorStyle::Soft { 20.0 } else { 10.0 };
    let fill = |hue, saturation, tone| {
        let ink = if accent.on_primary == WHITE { WHITE } else { Hct::from(hue, saturation, ink_tone).to_int() };
        (Hct::from(hue, saturation, tone).to_int(), ink)
    };
    let rotated = |offset: f64| {
        let hue = (seed.hue + offset).rem_euclid(360.0);
        let distance = (hue - 25.0 + 180.0).rem_euclid(360.0) - 180.0;
        let safe = if distance.abs() < 35.0 { (25.0 + offset.signum() * 45.0).rem_euclid(360.0) } else { hue };
        fill(safe, chroma, main.tone)
    };
    let (data, on_data) = rotated(108.0);
    let (settings, on_settings) = rotated(-60.0);
    let neutral = if main.chroma >= 24.0 { main.tone }
        else if accent.on_primary == WHITE { main.tone - 14.0 } else { main.tone + 14.0 };
    let (system, on_system) = fill(seed.hue, (chroma / 4.0).min(12.0), neutral);
    [accent.primary, accent.on_primary, data, on_data, settings, on_settings, system, on_system]
}

pub fn seeded(seed: u32, dark: bool, style: ColorStyle) -> Accent {
    let source = Hct::from_int(seed);
    let scheme = Scheme::new(source, style, dark);
    let container = TonalPalette::of(scheme.primary.hue, scheme.primary.chroma.min(PRIMARY_CONTAINER_CHROMA));
    let (primary, on_primary) = match style {
        // _accent: the seed itself where its tone is in bounds.
        ColorStyle::Vivid | ColorStyle::Tinted => {
            let tone = if dark {
                (source.tone + DARK_ACCENT_LIFT).clamp(MIN_DARK_ACCENT_TONE, MAX_DARK_ACCENT_TONE)
            } else {
                source.tone.clamp(MIN_ACCENT_TONE, MAX_ACCENT_TONE)
            };
            let primary = if tone == source.tone { seed | 0xFF00_0000 } else { Hct::from(source.hue, source.chroma, tone).to_int() };
            let on = if tone <= MAX_ACCENT_TONE { WHITE } else { TonalPalette::of(source.hue, source.chroma).get(10.0) };
            (primary, on)
        }
        ColorStyle::Soft | ColorStyle::Monochrome => (scheme.primary(), scheme.on_primary()),
    };
    Accent {
        primary,
        on_primary,
        primary_container: container.get(if dark { 30.0 } else { 90.0 }),
        on_primary_container: container.get(if dark { 90.0 } else { 30.0 }),
    }
}

/// color.dart's surface chroma caps and its dark tones for the card, block
/// and inset levels.
const SURFACE_CHROMA: f64 = 3.0;
const PAPER_CHROMA: f64 = 1.5;
const TINT_DIVISOR: f64 = 6.0;
const MAX_TINT_CHROMA: f64 = 10.0;
const DARK_ON_SURFACE_TONE: f64 = 97.0;
const DARK_CARD_TONE: f64 = 15.0;
const DARK_BLOCK_TONE: f64 = 21.0;
const DARK_INSET_TONE: f64 = 27.0;

/// The surface roles this app's palette reads, per surface.dart's levels:
/// page (light surfaceContainer, dark surface), card (light surfaceBright,
/// dark surfaceContainer), side the inset level (surfaceContainerHighest;
/// surfaceContainerLow in the dark),
/// border surfaceContainerHigh and text onSurface. Muted text keeps this
/// app's tones on the neutral-variant palette (adaptation: upstream's
/// captions mix several roles).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surfaces {
    pub page: u32,
    pub card: u32,
    pub side: u32,
    /// SurfaceLevel.inset, and onSurfaceVariant.
    pub inset: u32,
    pub on_variant: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
}

/// seededColorScheme's neutral roles, then toPureBlack in the dark.
pub fn surfaces(seed: u32, dark: bool, style: ColorStyle, pure_black: bool) -> Surfaces {
    let source = Hct::from_int(seed);
    // DynamicScheme: content's neutrals follow the seed's chroma, tonal
    // spot's are fixed, monochrome's grey.
    let (neutral, variant) = match style {
        ColorStyle::Vivid | ColorStyle::Tinted => (source.chroma / 8.0, source.chroma / 8.0 + 4.0),
        ColorStyle::Soft => (6.0, 8.0),
        ColorStyle::Monochrome => (0.0, 0.0),
    };
    let tint = (style == ColorStyle::Tinted).then(|| (source.chroma / TINT_DIVISOR).min(MAX_TINT_CHROMA));
    let role = |max: f64, light: f64, dark_tone: f64| -> Hct {
        Hct::from(source.hue, tint.unwrap_or(neutral.min(max)), if dark { dark_tone } else { light })
    };
    let paper = if dark { SURFACE_CHROMA } else { PAPER_CHROMA };
    let surface = role(paper, 98.0, 6.0);
    let bright = role(paper, 98.0, 24.0);
    let container = role(SURFACE_CHROMA, 94.0, DARK_CARD_TONE);
    let high = role(SURFACE_CHROMA, 92.0, DARK_BLOCK_TONE);
    let highest = role(SURFACE_CHROMA, 90.0, DARK_INSET_TONE);
    let low = role(SURFACE_CHROMA, 96.0, 10.0);
    // toPureBlack: surface is black and the rest drop by its tone.
    let shift = if dark && pure_black { surface.tone } else { 0.0 };
    let lower = |c: Hct| Hct::from(c.hue, c.chroma, (c.tone - shift).clamp(0.0, 100.0)).to_int();
    let text = TonalPalette::of(source.hue, neutral).get(if dark { DARK_ON_SURFACE_TONE } else { 10.0 });
    let muted = TonalPalette::of(source.hue, variant).get(if dark { 72.0 } else { 46.0 });
    Surfaces {
        page: if dark { if pure_black { 0xFF00_0000 } else { surface.to_int() } } else { container.to_int() },
        card: if dark { lower(container) } else { bright.to_int() },
        // Light: the inset level; dark: surfaceContainerLow, which keeps the
        // sidebar and tonal fills just under the cards as this app's palette had.
        side: if dark { lower(low) } else { highest.to_int() },
        inset: if dark { lower(highest) } else { highest.to_int() },
        on_variant: TonalPalette::of(source.hue, variant).get(if dark { 80.0 } else { 30.0 }),
        border: lower(high),
        text,
        muted,
    }
}

/// common/constant.dart:defaultPrimaryColor: the app icon's red (v0.9.7
/// 3c28939b).
pub const DEFAULT_PRIMARY_COLOR: u32 = 0xFFF4_4847;

/// common/constant.dart:defaultPrimaryColors: the app's own red, then iOS
/// 27's system colours with the deeper blue, in the order of the macOS
/// accent colours, without the system red that looks the same (d7b30a40).
pub const DEFAULT_PRIMARY_COLORS: [u32; 8] =
    [DEFAULT_PRIMARY_COLOR, 0xFF007AFF, 0xFFCB30E0, 0xFFFF2D55, 0xFFFF8D28, 0xFFFFCC00, 0xFF34C759, 0xFF8E8E93];

/// Color.hex: `#RRGGBB`, as upstream labels a swatch.
pub fn hex(argb: u32) -> String {
    format!("#{:06X}", argb & 0xFF_FFFF)
}

/// HexColorField._parse: exactly six hex digits (the field takes no `#`;
/// one pasted with it is dropped here).
pub fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok().map(|rgb| 0xFF00_0000 | rgb)
}

/// ThemeData.estimateBrightnessForColor: whether a check on it should be white.
pub fn is_dark(argb: u32) -> bool {
    let [r, g, b] = channels(argb).map(|c| {
        let c = c as f64 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    (luminance + 0.05) * (luminance + 0.05) <= 0.15
}

// ---- FlClash lib/widgets/palette.dart: the custom colour sheet's picker ----

/// _ColorGrid: iOS's columns from sky blue round through red to green.
const GRID_HUES: [f64; 12] = [230.0, 262.0, 285.0, 310.0, 340.0, 20.0, 40.0, 60.0, 80.0, 100.0, 120.0, 145.0];
const GRID_TONES: [f64; 9] = [25.0, 33.0, 41.0, 49.0, 57.0, 65.0, 73.0, 81.0, 89.0];
pub const GRID_COLUMNS: usize = GRID_HUES.len();
pub const GRID_ROWS: usize = GRID_TONES.len() + 1;

/// _ColorGrid._rows: a row of grays from white to black, then each tone
/// at the most chroma each hue holds.
pub fn palette_grid() -> Vec<u32> {
    let mut cells = Vec::with_capacity(GRID_COLUMNS * GRID_ROWS);
    for column in 0..GRID_COLUMNS {
        cells.push(Hct::from(0.0, 0.0, 100.0 - column as f64 * 100.0 / (GRID_COLUMNS - 1) as f64).to_int());
    }
    for tone in GRID_TONES {
        for hue in GRID_HUES {
            cells.push(Hct::from(hue, 200.0, tone).to_int());
        }
    }
    cells
}

fn unit_rgb(argb: u32) -> [f64; 3] {
    channels(argb).map(|c| c as f64 / 255.0)
}

/// HSVColor._getHue / HSLColor's: NaN (a gray) is 0.
fn hue_of_rgb([r, g, b]: [f64; 3], max: f64, delta: f64) -> f64 {
    let hue = if max == 0.0 || delta == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    if hue.is_nan() {
        0.0
    } else {
        hue
    }
}

/// _colorFromHue.
fn color_from_hue(hue: f64, chroma: f64, secondary: f64, matched: f64) -> u32 {
    let (r, g, b) = match hue {
        h if h < 60.0 => (chroma, secondary, 0.0),
        h if h < 120.0 => (secondary, chroma, 0.0),
        h if h < 180.0 => (0.0, chroma, secondary),
        h if h < 240.0 => (0.0, secondary, chroma),
        h if h < 300.0 => (secondary, 0.0, chroma),
        _ => (chroma, 0.0, secondary),
    };
    let c = |x: f64| ((x + matched) * 255.0).round().clamp(0.0, 255.0) as u32;
    argb_from_rgb(c(r), c(g), c(b))
}

/// HSVColor.fromColor: (hue, saturation, value).
pub fn hsv_of(argb: u32) -> (f64, f64, f64) {
    let rgb = unit_rgb(argb);
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    let delta = max - min;
    (hue_of_rgb(rgb, max, delta), if max == 0.0 { 0.0 } else { delta / max }, max)
}

/// HSVColor.toColor.
pub fn from_hsv(hue: f64, saturation: f64, value: f64) -> u32 {
    let hue = hue.clamp(0.0, 360.0);
    let chroma = saturation.clamp(0.0, 1.0) * value.clamp(0.0, 1.0);
    let secondary = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    color_from_hue(hue, chroma, secondary, value.clamp(0.0, 1.0) - chroma)
}

/// HSLColor.fromColor: (hue, lightness); the spectrum is at full saturation.
pub fn hsl_of(argb: u32) -> (f64, f64) {
    let rgb = unit_rgb(argb);
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    (hue_of_rgb(rgb, max, max - min), (max + min) / 2.0)
}

/// HSLColor.fromAHSL(1, hue, saturation, lightness).toColor().
pub fn from_hsl(hue: f64, saturation: f64, lightness: f64) -> u32 {
    let hue = hue.clamp(0.0, 360.0);
    let lightness = lightness.clamp(0.0, 1.0);
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation.clamp(0.0, 1.0);
    let secondary = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    color_from_hue(hue, chroma, secondary, lightness - chroma / 2.0)
}

/// _SpectrumState._handlePicked: a point on the pad, as fractions.
pub fn spectrum_color(x: f64, y: f64) -> u32 {
    from_hsl((x.clamp(0.0, 1.0) * 360.0).clamp(0.0, 359.99), 1.0, 1.0 - y.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_badges_follow_brightness_style_and_error_exclusion() {
        for dark in [false, true] {
            for style in [ColorStyle::Vivid, ColorStyle::Tinted, ColorStyle::Soft, ColorStyle::Monochrome] {
                for seed in [0xff007aff, 0xff888888, 0xffffcc00, 0xff000000] {
                    let accent = seeded(seed, dark, style);
                    let colors = glyph_fills(seed, dark, style, accent);
                    if style == ColorStyle::Monochrome {
                        for pair in colors.chunks_exact(2) {
                            assert_eq!(pair[1], if dark { 0xff000000 } else { WHITE });
                        }
                        assert_eq!(lstar_from_argb(colors[0]) > lstar_from_argb(colors[6]), dark);
                    } else {
                        assert_eq!(&colors[..2], &[accent.primary, accent.on_primary]);
                        if seed == 0xff007aff {
                            // Blue + 108° would approach the red error hue.
                            assert!((Hct::from_int(colors[2]).hue - 70.0).abs() < 3.0);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn hct_round_trips_and_matches_material_values() {
        // material_color_utilities' cam_test: pure red, green and blue.
        for (argb, hue, chroma) in [(0xFFFF0000, 27.408, 113.357), (0xFF00FF00, 142.139, 108.410), (0xFF0000FF, 282.788, 87.230)] {
            let h = Hct::from_int(argb);
            assert!((h.hue - hue).abs() < 0.01 && (h.chroma - chroma).abs() < 0.01, "{argb:08X} {} {}", h.hue, h.chroma);
        }
        for argb in [0xFF4285F4, 0xFFFF2D55, 0xFF34C759, 0xFF8E8E93, 0xFFFFCC00, 0xFF000000, 0xFFFFFFFF] {
            let h = Hct::from_int(argb);
            assert_eq!(Hct::from(h.hue, h.chroma, h.tone).to_int(), argb, "{argb:08X}");
        }
        // A tone's gray has that L*.
        assert!((Hct::from(0.0, 0.0, 50.0).tone - 50.0).abs() < 0.5);
    }

    #[test]
    fn the_default_blue_is_its_own_light_accent() {
        let light = seeded(DEFAULT_PRIMARY_COLOR, false, ColorStyle::Vivid);
        assert_eq!(light.primary, DEFAULT_PRIMARY_COLOR);
        assert_eq!(light.on_primary, WHITE);
        let dark = seeded(DEFAULT_PRIMARY_COLOR, true, ColorStyle::Vivid);
        let (l, d) = (Hct::from_int(light.primary), Hct::from_int(dark.primary));
        assert!((d.tone - (l.tone + DARK_ACCENT_LIFT).clamp(50.0, 75.0)).abs() < 0.6);
        assert!((d.hue - l.hue).abs() < 2.0);
        // The containers are pale and dark blues.
        assert!(Hct::from_int(light.primary_container).tone > 88.0);
        assert!(Hct::from_int(dark.primary_container).tone < 32.0);
    }

    #[test]
    fn styles_follow_their_variants() {
        for seed in DEFAULT_PRIMARY_COLORS {
            for dark in [false, true] {
                let mono = seeded(seed, dark, ColorStyle::Monochrome);
                assert!(Hct::from_int(mono.primary).chroma < 3.0);
                assert!(Hct::from_int(mono.primary_container).chroma < 3.0);
                let soft = seeded(seed, dark, ColorStyle::Soft);
                let p = Hct::from_int(soft.primary);
                // tonalSpot: tone 40 / 80, chroma no more than 36.
                assert!((p.tone - if dark { 80.0 } else { 40.0 }).abs() < 1.0, "{seed:08X} {dark} {}", p.tone);
                assert!(p.chroma < 37.0);
                // onPrimary reads on primary.
                assert!(ratio_of_tones(p.tone, Hct::from_int(soft.on_primary).tone) >= 4.5);
                // Light vivid accents stay within tones 35 to 60.
                let vivid = Hct::from_int(seeded(seed, false, ColorStyle::Vivid).primary);
                assert!((34.5..=60.5).contains(&vivid.tone), "{seed:08X} {}", vivid.tone);
            }
        }
        // Yellow's lifted dark accent takes a dark check.
        let yellow = seeded(0xFFFFCC00, true, ColorStyle::Vivid);
        assert_ne!(yellow.on_primary, WHITE);
    }

    #[test]
    fn palette_conversions_match_flutters() {
        let grid = palette_grid();
        assert_eq!(grid.len(), GRID_COLUMNS * GRID_ROWS);
        assert_eq!((grid[0], grid[GRID_COLUMNS - 1]), (0xFFFFFFFF, 0xFF000000));
        // HSVColor round trips the former default blue: 211°, 100%, 100%.
        let (h, s, v) = hsv_of(0xFF007AFF);
        assert!((h - 211.29).abs() < 0.01 && s == 1.0 && v == 1.0, "{h}");
        assert_eq!(from_hsv(h, s, v), 0xFF007AFF);
        let (h, s, v) = hsv_of(DEFAULT_PRIMARY_COLOR);
        assert_eq!(from_hsv(h, s, v), DEFAULT_PRIMARY_COLOR);
        assert_eq!(hsv_of(0xFF808080).0, 0.0);
        assert_eq!(from_hsv(0.0, 0.0, 0.5), 0xFF808080);
        // The spectrum: hue across, HSL lightness down, full saturation.
        assert_eq!(spectrum_color(0.0, 0.5), 0xFFFF0000);
        assert_eq!(spectrum_color(1.0, 0.0), 0xFFFFFFFF);
        assert_eq!(spectrum_color(0.5, 1.0), 0xFF000000);
        assert_eq!(spectrum_color(1.0 / 3.0, 0.5), 0xFF00FF00);
        let (h, l) = hsl_of(0xFF00FF00);
        assert!((h - 120.0).abs() < 1e-9 && (l - 0.5).abs() < 1e-9);
        assert_eq!(from_hsl(240.0, 1.0, 0.25), 0xFF000080);
    }

    /// ui/appearance.slint starts at the default colour's roles, which the
    /// first frame and the offscreen previews show.
    #[test]
    fn appearance_defaults_are_the_default_colors() {
        let slint = include_str!("../ui/appearance.slint");
        let read = |name: &str| {
            let at = slint.find(&format!("property <color> {name}: #")).unwrap_or_else(|| panic!("{name}"));
            let hex = &slint[at..].split('#').nth(1).unwrap()[..6];
            0xFF00_0000 | u32::from_str_radix(hex, 16).unwrap()
        };
        let mut wrong = Vec::new();
        for dark in [false, true] {
            let side = if dark { "dark" } else { "light" };
            let a = seeded(DEFAULT_PRIMARY_COLOR, dark, ColorStyle::Vivid);
            let s = surfaces(DEFAULT_PRIMARY_COLOR, dark, ColorStyle::Vivid, false);
            for (role, want) in [("accent", a.primary), ("on-accent", a.on_primary), ("container", a.primary_container), ("page", s.page), ("card", s.card), ("side", s.side), ("border", s.border), ("text", s.text), ("muted", s.muted)] {
                let name = format!("{role}-{side}");
                if read(&name) != want {
                    wrong.push(format!("{name}: {}", hex(want).to_lowercase()));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("; "));
    }

    #[test]
    fn hex_labels_and_parses() {
        assert_eq!(hex(DEFAULT_PRIMARY_COLOR), "#F44847");
        assert_eq!(parse_hex("#f44847"), Some(DEFAULT_PRIMARY_COLOR));
        assert_eq!(parse_hex("fc0"), None);
        assert_eq!(parse_hex("12345"), None);
        assert!(is_dark(DEFAULT_PRIMARY_COLOR));
        assert!(!is_dark(0xFFFFCC00));
        assert_eq!(ColorStyle::read("tonalSpot"), ColorStyle::Soft);
        assert_eq!(ColorStyle::read("x"), ColorStyle::Vivid);
    }

    #[test]
    fn surfaces_follow_the_seed_and_style() {
        let tone = |argb: u32| Hct::from_int(argb).tone;
        let chroma = |argb: u32| Hct::from_int(argb).chroma;
        let light = surfaces(DEFAULT_PRIMARY_COLOR, false, ColorStyle::Vivid, false);
        // surface.dart's levels: the page under the cards, the inset darker.
        assert!((tone(light.page) - 94.0).abs() < 0.6 && (tone(light.card) - 98.0).abs() < 0.6);
        assert!((tone(light.side) - 90.0).abs() < 0.6 && (tone(light.border) - 92.0).abs() < 0.6);
        assert!(chroma(light.page) <= 3.2 && chroma(light.card) <= 1.7);
        let dark = surfaces(DEFAULT_PRIMARY_COLOR, true, ColorStyle::Vivid, false);
        assert!((tone(dark.page) - 6.0).abs() < 0.6 && (tone(dark.card) - 15.0).abs() < 0.6 && (tone(dark.side) - 10.0).abs() < 0.6);
        assert!((tone(dark.text) - 97.0).abs() < 0.6);
        // 氛围 tints the paper with up to a tenth of chroma; 鲜明 stays near grey.
        let tinted = surfaces(DEFAULT_PRIMARY_COLOR, false, ColorStyle::Tinted, false);
        assert!(chroma(tinted.page) > 5.0 && tinted.page != light.page);
        let mono = surfaces(DEFAULT_PRIMARY_COLOR, false, ColorStyle::Monochrome, false).page;
        // Monochrome has no neutral chroma: an exact grey.
        assert!(mono & 0xFF == (mono >> 8) & 0xFF && mono & 0xFF == (mono >> 16) & 0xFF, "{mono:08x}");
        // toPureBlack: a black page, the card dropped by the surface's tone.
        let black = surfaces(DEFAULT_PRIMARY_COLOR, true, ColorStyle::Vivid, true);
        assert_eq!(black.page, 0xFF00_0000);
        assert!((tone(black.card) - 9.0).abs() < 0.6);
        assert_eq!(surfaces(DEFAULT_PRIMARY_COLOR, false, ColorStyle::Vivid, true), light);
    }

}
