mod timezones;

use std::collections::HashMap;
use std::fmt;

use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use icalendar::{
    Calendar, CalendarDateTime, Component, DatePerhapsTime, Event, EventLike, EventStatus,
};

use crate::dates::Period;

const MOST_OCCURRENCES_PER_EVENT: u16 = 1000;
const UNTITLED: &str = "(no title)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appointment {
    pub title: String,
    pub when: When,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    AllDay {
        first: NaiveDate,
        last: NaiveDate,
    },
    Timed {
        start: NaiveDateTime,
        end: NaiveDateTime,
    },
}

impl When {
    fn first_day(&self) -> NaiveDate {
        match self {
            Self::AllDay { first, .. } => *first,
            Self::Timed { start, .. } => start.date(),
        }
    }

    fn last_day(&self) -> NaiveDate {
        match self {
            Self::AllDay { last, .. } => *last,
            Self::Timed { start, end } if end > start && end.time() == NaiveTime::MIN => {
                end.date().pred_opt().unwrap_or(end.date())
            }
            Self::Timed { end, .. } => end.date(),
        }
    }

    fn overlaps(&self, period: &Period) -> bool {
        self.first_day() <= period.until && self.last_day() >= period.from
    }

    fn starting_time(&self) -> Option<NaiveTime> {
        match self {
            Self::AllDay { .. } => None,
            Self::Timed { start, .. } => Some(start.time()),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Appointments {
    pub found: Vec<Appointment>,
    pub unreadable: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct NotACalendar(String);

impl fmt::Display for NotACalendar {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "not an iCalendar file: {}", self.0)
    }
}

impl std::error::Error for NotACalendar {}

pub fn read(ics: &str, period: &Period, zone: Tz) -> Result<Appointments, NotACalendar> {
    let calendar: Calendar = timezones::with_known_zones(ics)
        .parse()
        .map_err(NotACalendar)?;
    let events: Vec<&Event> = calendar.events().collect();
    let moved = moved_occurrences(&events, zone);

    let mut appointments = Appointments::default();
    for event in events.into_iter().filter(|event| !is_cancelled(event)) {
        let moved_away = event
            .get_uid()
            .and_then(|uid| moved.get(uid))
            .map_or(&[][..], Vec::as_slice);
        match occurrences(event, moved_away, period, zone) {
            Some(found) => appointments.found.extend(
                found
                    .into_iter()
                    .filter(|when| when.overlaps(period))
                    .map(|when| Appointment {
                        title: title(event),
                        when,
                    }),
            ),
            None => appointments.unreadable.push(title(event)),
        }
    }
    appointments.found.sort_by(|left, right| {
        (
            left.when.first_day(),
            left.when.starting_time(),
            &left.title,
        )
            .cmp(&(
                right.when.first_day(),
                right.when.starting_time(),
                &right.title,
            ))
    });
    Ok(appointments)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Start {
    Day(NaiveDate),
    Moment(DateTime<Tz>),
}

#[derive(Debug, Clone, Copy)]
enum Item {
    AllDay {
        first: NaiveDate,
        extra_days: u64,
    },
    Timed {
        start: DateTime<Tz>,
        length: TimeDelta,
    },
}

impl Item {
    fn of(event: &Event, zone: Tz) -> Option<Self> {
        let start = start_of(&event.get_start()?, zone)?;
        let end = match event.get_end() {
            Some(end) => Some(start_of(&end, zone)?),
            None => None,
        };
        Some(match (start, end) {
            (Start::Day(first), Some(Start::Day(after_last))) => Self::AllDay {
                first,
                extra_days: u64::try_from((after_last - first).num_days() - 1).unwrap_or(0),
            },
            (Start::Day(first), _) => Self::AllDay {
                first,
                extra_days: 0,
            },
            (Start::Moment(start), Some(Start::Moment(end))) => Self::Timed {
                start,
                length: (end - start).max(TimeDelta::zero()),
            },
            (Start::Moment(start), _) => Self::Timed {
                start,
                length: TimeDelta::zero(),
            },
        })
    }

    fn start(&self) -> Start {
        match self {
            Self::AllDay { first, .. } => Start::Day(*first),
            Self::Timed { start, .. } => Start::Moment(*start),
        }
    }

    fn reach(&self) -> TimeDelta {
        match self {
            Self::AllDay { extra_days, .. } => TimeDelta::days(*extra_days as i64 + 1),
            Self::Timed { length, .. } => *length,
        }
    }

    fn repeated_at(&self, occurrence: &DateTime<icalendar::Tz>, zone: Tz) -> Option<Self> {
        Some(match *self {
            Self::AllDay { extra_days, .. } => Self::AllDay {
                first: occurrence.date_naive(),
                extra_days,
            },
            Self::Timed { length, .. } if occurrence.timezone().is_local() => Self::Timed {
                start: zone
                    .from_local_datetime(&occurrence.naive_local())
                    .earliest()?,
                length,
            },
            Self::Timed { length, .. } => Self::Timed {
                start: occurrence.with_timezone(&zone),
                length,
            },
        })
    }

    fn when(&self) -> When {
        match *self {
            Self::AllDay { first, extra_days } => When::AllDay {
                first,
                last: first + Days::new(extra_days),
            },
            Self::Timed { start, length } => When::Timed {
                start: start.naive_local(),
                end: (start + length).naive_local(),
            },
        }
    }
}

fn occurrences(
    event: &Event,
    moved_away: &[Start],
    period: &Period,
    zone: Tz,
) -> Option<Vec<When>> {
    let item = Item::of(event, zone)?;

    if !repeats(event) || event.get_recurrence_id().is_some() {
        return Some(vec![item.when()]);
    }

    let earliest = Utc.from_utc_datetime(&(period.from - Days::new(1)).and_time(NaiveTime::MIN))
        - item.reach();
    let latest = Utc.from_utc_datetime(&(period.until + Days::new(2)).and_time(NaiveTime::MIN));
    let in_window = event
        .get_recurrence()
        .ok()?
        .after(earliest.with_timezone(&icalendar::Tz::UTC))
        .before(latest.with_timezone(&icalendar::Tz::UTC))
        .all(MOST_OCCURRENCES_PER_EVENT)
        .dates;

    Some(
        in_window
            .iter()
            .filter_map(|occurrence| item.repeated_at(occurrence, zone))
            .filter(|repeated| !moved_away.contains(&repeated.start()))
            .map(|repeated| repeated.when())
            .collect(),
    )
}

fn start_of(value: &DatePerhapsTime, zone: Tz) -> Option<Start> {
    let moment = match value {
        DatePerhapsTime::Date(day) => return Some(Start::Day(*day)),
        DatePerhapsTime::DateTime(CalendarDateTime::Utc(moment)) => moment.with_timezone(&zone),
        DatePerhapsTime::DateTime(CalendarDateTime::WithTimezone { date_time, tzid }) => tzid
            .parse::<Tz>()
            .ok()?
            .from_local_datetime(date_time)
            .earliest()?
            .with_timezone(&zone),
        DatePerhapsTime::DateTime(CalendarDateTime::Floating(local)) => {
            zone.from_local_datetime(local).earliest()?
        }
    };
    Some(Start::Moment(moment))
}

fn moved_occurrences<'a>(events: &[&'a Event], zone: Tz) -> HashMap<&'a str, Vec<Start>> {
    let mut moved: HashMap<&str, Vec<Start>> = HashMap::new();
    for event in events {
        if let (Some(uid), Some(original)) = (event.get_uid(), event.get_recurrence_id())
            && let Some(original) = start_of(&original, zone)
        {
            moved.entry(uid).or_default().push(original);
        }
    }
    moved
}

fn repeats(event: &Event) -> bool {
    event.property_value("RRULE").is_some() || event.multi_properties().contains_key("RDATE")
}

fn is_cancelled(event: &Event) -> bool {
    event.get_status() == Some(EventStatus::Cancelled)
}

fn title(event: &Event) -> String {
    event
        .get_summary()
        .map(str::trim)
        .filter(|summary| !summary.is_empty())
        .unwrap_or(UNTITLED)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::Brussels;

    fn day(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn at(month: u32, on: u32, hour: u32, minute: u32) -> NaiveDateTime {
        day(month, on).and_hms_opt(hour, minute, 0).unwrap()
    }

    fn period(from: NaiveDate, until: NaiveDate) -> Period {
        Period { from, until }
    }

    fn calendar(events: &[&str]) -> String {
        let mut ics = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//vt//test//EN\r\n");
        for event in events {
            ics.push_str("BEGIN:VEVENT\r\n");
            for line in event.lines() {
                ics.push_str(line.trim());
                ics.push_str("\r\n");
            }
            ics.push_str("END:VEVENT\r\n");
        }
        ics.push_str("END:VCALENDAR\r\n");
        ics
    }

    fn read_between(events: &[&str], from: NaiveDate, until: NaiveDate) -> Appointments {
        read(&calendar(events), &period(from, until), Brussels).unwrap()
    }

    fn timed(title: &str, start: NaiveDateTime, end: NaiveDateTime) -> Appointment {
        Appointment {
            title: title.to_string(),
            when: When::Timed { start, end },
        }
    }

    fn all_day(title: &str, first: NaiveDate, last: NaiveDate) -> Appointment {
        Appointment {
            title: title.to_string(),
            when: When::AllDay { first, last },
        }
    }

    #[test]
    fn reads_a_meeting_in_the_local_time_of_the_reader() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Stand-up
               DTSTART:20261201T090000Z
               DTEND:20261201T091500Z"],
            day(12, 1),
            day(12, 1),
        );

        assert_eq!(
            appointments.found,
            vec![timed("Stand-up", at(12, 1, 10, 0), at(12, 1, 10, 15))]
        );
        assert!(appointments.unreadable.is_empty());
    }

    #[test]
    fn reads_a_meeting_in_a_windows_time_zone() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Sprint review
               DTSTART;TZID=GTB Standard Time:20261201T110000
               DTEND;TZID=GTB Standard Time:20261201T120000"],
            day(12, 1),
            day(12, 1),
        );

        assert_eq!(
            appointments.found,
            vec![timed("Sprint review", at(12, 1, 10, 0), at(12, 1, 11, 0))]
        );
    }

    #[test]
    fn a_meeting_without_a_zone_happens_in_the_local_time_of_the_reader() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Koffie met Noor
               DTSTART:20261201T150000
               DTEND:20261201T153000"],
            day(12, 1),
            day(12, 1),
        );

        assert_eq!(
            appointments.found,
            vec![timed(
                "Koffie met Noor",
                at(12, 1, 15, 0),
                at(12, 1, 15, 30)
            )]
        );
    }

    #[test]
    fn leaves_out_what_happens_outside_the_period() {
        let appointments = read_between(
            &[
                "UID:1
                 SUMMARY:Gisteren
                 DTSTART:20261130T090000Z",
                "UID:2
                 SUMMARY:Overmorgen
                 DTSTART:20261203T090000Z",
            ],
            day(12, 1),
            day(12, 2),
        );

        assert!(appointments.found.is_empty());
    }

    #[test]
    fn an_all_day_item_ends_the_day_before_its_end_date() {
        let appointments = read_between(
            &[
                "UID:1
                 SUMMARY:Tandarts bellen
                 DTSTART;VALUE=DATE:20261202
                 DTEND;VALUE=DATE:20261203",
                "UID:2
                 SUMMARY:Verlof
                 DTSTART;VALUE=DATE:20261130
                 DTEND;VALUE=DATE:20261205",
            ],
            day(12, 2),
            day(12, 2),
        );

        assert_eq!(
            appointments.found,
            vec![
                all_day("Verlof", day(11, 30), day(12, 4)),
                all_day("Tandarts bellen", day(12, 2), day(12, 2)),
            ]
        );
    }

    #[test]
    fn a_meeting_that_ends_at_midnight_does_not_reach_the_next_day() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Release
               DTSTART;TZID=Europe/Brussels:20261201T220000
               DTEND;TZID=Europe/Brussels:20261202T000000"],
            day(12, 2),
            day(12, 2),
        );

        assert!(appointments.found.is_empty());
    }

    #[test]
    fn a_meeting_through_the_night_reaches_the_next_day() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Migratie
               DTSTART;TZID=Europe/Brussels:20261201T220000
               DTEND;TZID=Europe/Brussels:20261202T020000"],
            day(12, 2),
            day(12, 2),
        );

        assert_eq!(
            appointments.found,
            vec![timed("Migratie", at(12, 1, 22, 0), at(12, 2, 2, 0))]
        );
    }

    #[test]
    fn repeats_a_weekly_meeting_in_the_period() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Stand-up
               DTSTART;TZID=Europe/Brussels:20260105T093000
               DTEND;TZID=Europe/Brussels:20260105T094500
               RRULE:FREQ=WEEKLY;BYDAY=MO,WE"],
            day(11, 30),
            day(12, 2),
        );

        assert_eq!(
            appointments.found,
            vec![
                timed("Stand-up", at(11, 30, 9, 30), at(11, 30, 9, 45)),
                timed("Stand-up", at(12, 2, 9, 30), at(12, 2, 9, 45)),
            ]
        );
    }

    #[test]
    fn a_repeating_meeting_keeps_its_local_time_across_summer_time() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Stand-up
               DTSTART;TZID=Romance Standard Time:20260601T093000
               DTEND;TZID=Romance Standard Time:20260601T094500
               RRULE:FREQ=WEEKLY"],
            day(11, 30),
            day(11, 30),
        );

        assert_eq!(
            appointments.found,
            vec![timed("Stand-up", at(11, 30, 9, 30), at(11, 30, 9, 45))]
        );
    }

    #[test]
    fn skips_an_occurrence_that_was_called_off() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Stand-up
               DTSTART;TZID=Europe/Brussels:20261130T093000
               RRULE:FREQ=DAILY;COUNT=3
               EXDATE;TZID=Romance Standard Time:20261201T093000"],
            day(11, 30),
            day(12, 2),
        );

        assert_eq!(
            appointments.found,
            vec![
                timed("Stand-up", at(11, 30, 9, 30), at(11, 30, 9, 30)),
                timed("Stand-up", at(12, 2, 9, 30), at(12, 2, 9, 30)),
            ]
        );
    }

    #[test]
    fn shows_a_moved_occurrence_at_its_new_time_only() {
        let appointments = read_between(
            &[
                "UID:standup
                 SUMMARY:Stand-up
                 DTSTART;TZID=Europe/Brussels:20261130T093000
                 DTEND;TZID=Europe/Brussels:20261130T094500
                 RRULE:FREQ=DAILY;COUNT=3",
                "UID:standup
                 RECURRENCE-ID;TZID=Europe/Brussels:20261201T093000
                 SUMMARY:Stand-up (later)
                 DTSTART;TZID=Europe/Brussels:20261201T140000
                 DTEND;TZID=Europe/Brussels:20261201T141500",
            ],
            day(12, 1),
            day(12, 1),
        );

        assert_eq!(
            appointments.found,
            vec![timed(
                "Stand-up (later)",
                at(12, 1, 14, 0),
                at(12, 1, 14, 15)
            )]
        );
    }

    #[test]
    fn leaves_out_a_cancelled_meeting_and_a_cancelled_occurrence() {
        let appointments = read_between(
            &[
                "UID:retro
                 SUMMARY:Retro
                 STATUS:CANCELLED
                 DTSTART:20261201T130000Z",
                "UID:standup
                 SUMMARY:Stand-up
                 DTSTART;TZID=Europe/Brussels:20261130T093000
                 RRULE:FREQ=DAILY;COUNT=3",
                "UID:standup
                 RECURRENCE-ID;TZID=Europe/Brussels:20261201T093000
                 SUMMARY:Stand-up
                 STATUS:CANCELLED
                 DTSTART;TZID=Europe/Brussels:20261201T093000",
            ],
            day(12, 1),
            day(12, 1),
        );

        assert!(appointments.found.is_empty());
    }

    #[test]
    fn repeats_an_all_day_item_on_its_days() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Container buitenzetten
               DTSTART;VALUE=DATE:20261103
               DTEND;VALUE=DATE:20261104
               RRULE:FREQ=WEEKLY"],
            day(11, 30),
            day(12, 6),
        );

        assert_eq!(
            appointments.found,
            vec![all_day("Container buitenzetten", day(12, 1), day(12, 1))]
        );
    }

    #[test]
    fn a_long_running_daily_meeting_still_reaches_the_period() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Stand-up
               DTSTART;TZID=Europe/Brussels:20200101T093000
               RRULE:FREQ=DAILY"],
            day(12, 1),
            day(12, 1),
        );

        assert_eq!(
            appointments.found,
            vec![timed("Stand-up", at(12, 1, 9, 30), at(12, 1, 9, 30))]
        );
    }

    #[test]
    fn repeats_a_meeting_without_a_zone_in_the_local_time_of_the_reader() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Sporten
               DTSTART:20260601T190000
               DTEND:20260601T200000
               RRULE:FREQ=WEEKLY"],
            day(11, 30),
            day(11, 30),
        );

        assert_eq!(
            appointments.found,
            vec![timed("Sporten", at(11, 30, 19, 0), at(11, 30, 20, 0))]
        );
    }

    #[test]
    fn a_time_that_summer_time_skips_cannot_be_read() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Nachtelijke deploy
               DTSTART;TZID=Europe/Brussels:20260329T023000"],
            day(3, 29),
            day(3, 29),
        );

        assert_eq!(appointments.unreadable, ["Nachtelijke deploy"]);
    }

    #[test]
    fn puts_all_day_items_first_and_then_meetings_by_time() {
        let appointments = read_between(
            &[
                "UID:1
                 SUMMARY:Lunch
                 DTSTART:20261201T110000Z",
                "UID:2
                 SUMMARY:Stand-up
                 DTSTART:20261201T083000Z",
                "UID:3
                 SUMMARY:Verjaardag Lotte
                 DTSTART;VALUE=DATE:20261201",
                "UID:4
                 SUMMARY:Demo
                 DTSTART:20261202T080000Z",
            ],
            day(12, 1),
            day(12, 2),
        );

        let titles: Vec<&str> = appointments
            .found
            .iter()
            .map(|appointment| appointment.title.as_str())
            .collect();
        assert_eq!(titles, ["Verjaardag Lotte", "Stand-up", "Lunch", "Demo"]);
    }

    #[test]
    fn an_item_without_a_summary_gets_a_placeholder_title() {
        let appointments =
            read_between(&["UID:1\nDTSTART:20261201T090000Z"], day(12, 1), day(12, 1));

        assert_eq!(appointments.found[0].title, "(no title)");
    }

    #[test]
    fn reads_escaped_characters_in_a_title() {
        let appointments = read_between(
            &["UID:1
               SUMMARY:Overleg\\, kort
               DTSTART:20261201T090000Z"],
            day(12, 1),
            day(12, 1),
        );

        assert_eq!(appointments.found[0].title, "Overleg, kort");
    }

    #[test]
    fn names_an_item_it_cannot_read_instead_of_dropping_it_silently() {
        let appointments = read_between(
            &[
                "UID:1
                 SUMMARY:Kapotte herhaling
                 DTSTART;TZID=Europe/Brussels:20261201T090000
                 RRULE:FREQ=SOMETIMES",
                "UID:2
                 SUMMARY:Zonder begin",
            ],
            day(12, 1),
            day(12, 1),
        );

        assert!(appointments.found.is_empty());
        assert_eq!(
            appointments.unreadable,
            ["Kapotte herhaling", "Zonder begin"]
        );
    }

    #[test]
    fn text_that_is_no_calendar_is_an_error() {
        let error = read(
            "<html>Not found</html>",
            &period(day(12, 1), day(12, 1)),
            Brussels,
        )
        .unwrap_err();

        assert!(error.to_string().starts_with("not an iCalendar file: "));
    }
}
