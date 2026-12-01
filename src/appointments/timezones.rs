use std::sync::LazyLock;

use chrono_tz::Tz;
use regex::{Captures, Regex};
use windows_timezones::WindowsTimezone;

static FOLDED_LINE_BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\r?\n[ \t]").unwrap());
static TIMEZONE_PARAMETER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#";TZID=(?:"([^"]*)"|([^;:]*))"#).unwrap());

pub fn with_known_zones(ics: &str) -> String {
    let unfolded = FOLDED_LINE_BREAK.replace_all(ics, "");
    TIMEZONE_PARAMETER
        .replace_all(&unfolded, |parameter: &Captures| {
            let name = parameter
                .get(1)
                .or_else(|| parameter.get(2))
                .map_or("", |name| name.as_str());
            match known_zone(name) {
                Some(zone) => format!(";TZID={}", zone.name()),
                None => String::new(),
            }
        })
        .into_owned()
}

fn known_zone(name: &str) -> Option<Tz> {
    name.parse::<Tz>()
        .ok()
        .or_else(|| name.parse::<WindowsTimezone>().ok()?.tzdb_id().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_zone_the_tz_database_knows() {
        assert_eq!(
            with_known_zones("DTSTART;TZID=Europe/Brussels:20261201T100000"),
            "DTSTART;TZID=Europe/Brussels:20261201T100000"
        );
    }

    #[test]
    fn names_a_windows_zone_the_way_the_tz_database_does() {
        assert_eq!(
            with_known_zones("DTSTART;TZID=Romance Standard Time:20261201T100000"),
            "DTSTART;TZID=Europe/Paris:20261201T100000"
        );
    }

    #[test]
    fn reads_a_quoted_zone() {
        assert_eq!(
            with_known_zones("EXDATE;TZID=\"W. Europe Standard Time\":20261208T100000"),
            "EXDATE;TZID=Europe/Berlin:20261208T100000"
        );
    }

    #[test]
    fn drops_a_zone_nobody_knows_so_the_time_counts_as_local() {
        assert_eq!(
            with_known_zones("DTSTART;TZID=Customized Time Zone:20261201T100000"),
            "DTSTART:20261201T100000"
        );
    }

    #[test]
    fn keeps_the_other_parameters_next_to_the_zone() {
        assert_eq!(
            with_known_zones(
                "RECURRENCE-ID;TZID=Romance Standard Time;VALUE=DATE-TIME:20261208T100000"
            ),
            "RECURRENCE-ID;TZID=Europe/Paris;VALUE=DATE-TIME:20261208T100000"
        );
    }

    #[test]
    fn unfolds_a_long_line_before_reading_its_zone() {
        assert_eq!(
            with_known_zones(
                "DTSTART;TZID=Romance Sta\r\n ndard Time:20261201T100000\r\nSUMMARY:Stand-up"
            ),
            "DTSTART;TZID=Europe/Paris:20261201T100000\r\nSUMMARY:Stand-up"
        );
    }

    #[test]
    fn leaves_the_definition_of_a_zone_alone() {
        assert_eq!(
            with_known_zones("BEGIN:VTIMEZONE\nTZID:Romance Standard Time\nEND:VTIMEZONE"),
            "BEGIN:VTIMEZONE\nTZID:Romance Standard Time\nEND:VTIMEZONE"
        );
    }
}
