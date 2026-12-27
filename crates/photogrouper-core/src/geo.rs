use crate::model::GeoPoint;

const EARTH_RADIUS_KM: f64 = 6371.0;

/// Haversine distance.
pub fn distance_km(a: GeoPoint, b: GeoPoint) -> f64 {
    let (lat_a, lat_b) = (a.lat.to_radians(), b.lat.to_radians());
    let d_lat = lat_b - lat_a;
    let d_lon = (b.lon - a.lon).to_radians();
    let h = (d_lat / 2.0).sin().powi(2) + lat_a.cos() * lat_b.cos() * (d_lon / 2.0).sin().powi(2);
    2.0 * EARTH_RADIUS_KM * h.sqrt().min(1.0).asin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_degree_of_latitude_is_about_111_km() {
        let a = GeoPoint {
            lat: 10.0,
            lon: 20.0,
        };
        let b = GeoPoint {
            lat: 11.0,
            lon: 20.0,
        };
        assert!((distance_km(a, b) - 111.19).abs() < 0.1);
    }

    #[test]
    fn distance_across_the_date_line_is_short() {
        let a = GeoPoint {
            lat: 0.0,
            lon: 179.9,
        };
        let b = GeoPoint {
            lat: 0.0,
            lon: -179.9,
        };
        assert!(distance_km(a, b) < 25.0);
    }
}
