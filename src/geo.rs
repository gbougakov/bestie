//! Belgian Lambert 2008 (EPSG:3812) -> ETRS89 latitude/longitude (inverse Lambert conformal conic, 2SP).
use std::sync::LazyLock;

struct P {
    e: f64,
    n: f64,
    af: f64,
    r0: f64,
    lon0: f64,
}

static PARAMS: LazyLock<P> = LazyLock::new(|| {
    let a = 6378137.0f64;
    let f: f64 = 1.0 / 298.257222101;
    let e: f64 = (2.0 * f - f * f).sqrt();
    let (lat1, lat2) = ((49.0 + 50.0 / 60.0f64).to_radians(), (51.0 + 10.0 / 60.0f64).to_radians());
    let lat0 = (50.0 + 47.0 / 60.0 + 52.134 / 3600.0f64).to_radians();
    let lon0 = (4.0 + 21.0 / 60.0 + 33.177 / 3600.0f64).to_radians();
    let m = |p: f64| p.cos() / (1.0 - e * e * p.sin().powi(2)).sqrt();
    let t = |p: f64| (std::f64::consts::FRAC_PI_4 - p / 2.0).tan() / ((1.0 - e * p.sin()) / (1.0 + e * p.sin())).powf(e / 2.0);
    let n = (m(lat1).ln() - m(lat2).ln()) / (t(lat1).ln() - t(lat2).ln());
    let big_f = m(lat1) / (n * t(lat1).powf(n));
    P { e, n, af: a * big_f, r0: a * big_f * t(lat0).powf(n), lon0 }
});

/// x, y in metres. Returns (lat, lon) in degrees.
pub fn lambert08_to_wgs84(x: f64, y: f64) -> (f64, f64) {
    let p = &*PARAMS;
    let (dx, dy) = (x - 649328.0, p.r0 - (y - 665262.0));
    let r = (dx * dx + dy * dy).sqrt();
    let t = (r / p.af).powf(1.0 / p.n);
    let theta = dx.atan2(dy);
    let mut lat = std::f64::consts::FRAC_PI_2 - 2.0 * t.atan();
    for _ in 0..6 {
        let es = p.e * lat.sin();
        lat = std::f64::consts::FRAC_PI_2 - 2.0 * (t * ((1.0 - es) / (1.0 + es)).powf(p.e / 2.0)).atan();
    }
    (lat.to_degrees(), (theta / p.n + p.lon0).to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_origin() {
        // by definition of EPSG:3812 the false origin maps to 50°47'52.134"N 4°21'33.177"E
        let (lat, lon) = lambert08_to_wgs84(649_328.0, 665_262.0);
        assert!((lat - 50.797815).abs() < 1e-7, "{lat}");
        assert!((lon - 4.359_215_833).abs() < 1e-7, "{lon}");
    }

    #[test]
    fn brussels_is_where_it_should_be() {
        let (lat, lon) = lambert08_to_wgs84(649_000.0, 671_000.0);
        assert!((50.84..50.86).contains(&lat) && (4.34..4.37).contains(&lon), "{lat} {lon}");
    }
}
