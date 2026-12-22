use std::f64::consts::{PI, TAU};

use glam::DVec3;

use crate::geo::{direction, wrap_angle};

const OBLIQUITY: f64 = 23.439_f64 * PI / 180.0;
const DAYS_PER_YEAR: f64 = 365.2422;
const DEGREES_PER_HOUR: f64 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunClock {
    day_of_year: f64,
    utc_hours: f64,
    hours_per_second: f64,
    fixed: Option<(f64, f64)>,
}

impl SunClock {
    pub fn new(utc_hours: f64, day_of_year: f64) -> Self {
        Self {
            day_of_year,
            utc_hours,
            hours_per_second: 0.0,
            fixed: None,
        }
    }

    pub fn set_time(&mut self, utc_hours: f64, day_of_year: f64) {
        self.utc_hours = utc_hours.rem_euclid(24.0);
        self.day_of_year = day_of_year.rem_euclid(DAYS_PER_YEAR);
        self.fixed = None;
    }

    pub fn set_subsolar(&mut self, latitude: f64, longitude: f64) {
        self.fixed = Some((latitude, longitude));
        self.utc_hours = (12.0 - longitude.to_degrees() / DEGREES_PER_HOUR).rem_euclid(24.0);
    }

    pub fn set_timelapse(&mut self, hours_per_second: f64) {
        self.hours_per_second = hours_per_second;
    }

    pub fn advance(&mut self, seconds: f64) -> f64 {
        let hours = self.hours_per_second * seconds;
        let total = self.utc_hours + hours;
        self.day_of_year = (self.day_of_year + (total / 24.0).floor()).rem_euclid(DAYS_PER_YEAR);
        self.utc_hours = total.rem_euclid(24.0);
        if let Some((_, longitude)) = &mut self.fixed {
            *longitude = wrap_angle(*longitude - (hours * DEGREES_PER_HOUR).to_radians());
        }
        hours
    }

    fn fractional_day(&self) -> f64 {
        self.day_of_year + self.utc_hours / 24.0
    }

    fn equation_of_time_hours(&self) -> f64 {
        let b = TAU * (self.fractional_day() - 81.0) / 364.0;
        (9.87 * (2.0 * b).sin() - 7.53 * b.cos() - 1.5 * b.sin()) / 60.0
    }

    fn ecliptic_longitude(&self) -> f64 {
        TAU * (self.fractional_day() - 80.0) / DAYS_PER_YEAR
    }

    pub fn subsolar(&self) -> (f64, f64) {
        if let Some(fixed) = self.fixed {
            return fixed;
        }
        let declination = (OBLIQUITY.sin() * self.ecliptic_longitude().sin()).asin();
        let solar_hours = self.utc_hours + self.equation_of_time_hours();
        let longitude = (-(solar_hours - 12.0) * DEGREES_PER_HOUR).to_radians();
        (declination, wrap_angle(longitude))
    }

    pub fn sun_direction(&self) -> DVec3 {
        let (latitude, longitude) = self.subsolar();
        direction(latitude, longitude)
    }

    pub fn sidereal_angle(&self) -> f64 {
        let lambda = self.ecliptic_longitude();
        let right_ascension = (OBLIQUITY.cos() * lambda.sin()).atan2(lambda.cos());
        let (_, longitude) = self.subsolar();
        right_ascension - longitude
    }

    pub fn celestial_rows(&self) -> [[f32; 4]; 3] {
        let (sin, cos) = self.sidereal_angle().sin_cos();
        [
            [-sin as f32, 0.0, cos as f32, 0.0],
            [cos as f32, 0.0, sin as f32, 0.0],
            [0.0, 1.0, 0.0, 0.0],
        ]
    }

    pub fn utc_hours(&self) -> f64 {
        self.utc_hours
    }

    pub fn day_of_year(&self) -> f64 {
        self.day_of_year
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn june_solstice_noon_puts_the_sun_over_the_tropic_of_cancer_at_greenwich() {
        let clock = SunClock::new(12.0, 171.0);
        let (latitude, longitude) = clock.subsolar();
        assert!((latitude.to_degrees() - 23.44).abs() < 0.3);
        assert!(longitude.to_degrees().abs() < 1.0);
    }

    #[test]
    fn timelapse_moves_the_fixed_subsolar_point_westward() {
        let mut clock = SunClock::new(0.0, 80.0);
        clock.set_subsolar(0.0, 0.0);
        clock.set_timelapse(1.0);
        clock.advance(2.0);
        let (_, longitude) = clock.subsolar();
        assert!((longitude.to_degrees() + 30.0).abs() < 1e-9);
    }

    #[test]
    fn celestial_rows_map_the_sun_to_its_right_ascension() {
        let clock = SunClock::new(7.5, 200.0);
        let sun = clock.sun_direction();
        let rows = clock.celestial_rows();
        let equatorial = rows.map(|row| {
            DVec3::new(f64::from(row[0]), f64::from(row[1]), f64::from(row[2])).dot(sun)
        });
        let lambda = clock.ecliptic_longitude();
        let right_ascension = (OBLIQUITY.cos() * lambda.sin()).atan2(lambda.cos());
        let measured = equatorial[1].atan2(equatorial[0]);
        let difference = wrap_angle(measured - right_ascension);
        assert!(difference.abs() < 1e-5);
    }
}
