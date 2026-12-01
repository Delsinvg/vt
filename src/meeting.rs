use std::fmt;

use crate::appointments::Planned;
use crate::select;
use crate::todo::MeetingLink;

const MEETING_WORD: &str = "meeting";
const SEARCH_SEPARATOR: char = '-';

#[derive(Debug, Clone, PartialEq)]
pub struct MeetingQuery {
    pub search: Option<String>,
}

#[derive(Debug, PartialEq)]
pub struct TwoMeetings(String, String);

impl fmt::Display for TwoMeetings {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(
            formatter,
            "@{} and @{} are both meetings; a todo belongs to one",
            self.0, self.1
        )
    }
}

impl std::error::Error for TwoMeetings {}

pub fn split_meeting<'a>(
    when: &[&'a str],
) -> Result<(Vec<&'a str>, Option<MeetingQuery>), TwoMeetings> {
    let mut dates = Vec::new();
    let mut meeting: Option<(&str, MeetingQuery)> = None;
    for &word in when {
        match query_in(word) {
            Some(query) => {
                if let Some((first, _)) = meeting.replace((word, query)) {
                    return Err(TwoMeetings(first.to_string(), word.to_string()));
                }
            }
            None => dates.push(word),
        }
    }
    Ok((dates, meeting.map(|(_, query)| query)))
}

fn query_in(word: &str) -> Option<MeetingQuery> {
    let (start, search) = match word.split_once(SEARCH_SEPARATOR) {
        Some((start, search)) => (start, Some(search)),
        None => (word, None),
    };
    if !start.eq_ignore_ascii_case(MEETING_WORD) {
        return None;
    }
    let search = search
        .map(|search| search.replace(SEARCH_SEPARATOR, " ").trim().to_string())
        .filter(|search| !search.is_empty());
    Some(MeetingQuery { search })
}

pub fn matching<'a>(planned: &'a [Planned], query: &MeetingQuery) -> Vec<&'a Planned> {
    let mut found: Vec<&Planned> = match &query.search {
        Some(search) => {
            let titles: Vec<&str> = planned
                .iter()
                .map(|planned| planned.appointment.title.as_str())
                .collect();
            select::matching_positions(&titles, search)
                .into_iter()
                .map(|position| &planned[position])
                .collect()
        }
        None => planned.iter().collect(),
    };
    found.sort_by(|left, right| {
        (
            left.appointment.when.first_day(),
            left.appointment.when.starting_time(),
            &left.appointment.title,
        )
            .cmp(&(
                right.appointment.when.first_day(),
                right.appointment.when.starting_time(),
                &right.appointment.title,
            ))
    });
    found
}

pub fn link_to(planned: &Planned) -> MeetingLink {
    MeetingLink {
        title: planned.appointment.title.clone(),
        day: planned.appointment.when.first_day(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appointments::{Appointment, When};
    use chrono::NaiveDate;

    fn day(on: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, on).unwrap()
    }

    fn planned(title: &str, on: u32, hour: u32) -> Planned {
        let start = day(on).and_hms_opt(hour, 0, 0).unwrap();
        Planned {
            calendar: "werk".to_string(),
            appointment: Appointment {
                title: title.to_string(),
                when: When::Timed { start, end: start },
            },
        }
    }

    fn week() -> Vec<Planned> {
        vec![
            planned("Team meeting", 2, 13),
            planned("Scrum Mobility", 7, 14),
            planned("CPO Meeting", 2, 13),
            planned("Scrum Mobility", 14, 14),
        ]
    }

    fn search(text: &str) -> MeetingQuery {
        MeetingQuery {
            search: Some(text.to_string()),
        }
    }

    fn titles_and_days(found: &[&Planned]) -> Vec<(String, NaiveDate)> {
        found
            .iter()
            .map(|planned| {
                let link = link_to(planned);
                (link.title, link.day)
            })
            .collect()
    }

    #[test]
    fn takes_the_meeting_word_out_of_the_dates() {
        assert_eq!(
            split_meeting(&["morgen", "meeting-cpo"]),
            Ok((vec!["morgen"], Some(search("cpo"))))
        );
        assert_eq!(split_meeting(&["friday"]), Ok((vec!["friday"], None)));
    }

    #[test]
    fn a_meeting_word_alone_searches_nothing_in_particular() {
        assert_eq!(
            split_meeting(&["meeting"]),
            Ok((Vec::new(), Some(MeetingQuery { search: None })))
        );
        assert_eq!(
            split_meeting(&["meeting-"]),
            Ok((Vec::new(), Some(MeetingQuery { search: None })))
        );
    }

    #[test]
    fn dashes_in_the_search_become_spaces_and_capitals_do_not_matter() {
        assert_eq!(
            split_meeting(&["Meeting-CPO-meeting"]),
            Ok((Vec::new(), Some(search("CPO meeting"))))
        );
    }

    #[test]
    fn a_word_that_only_starts_like_meeting_is_a_date_word() {
        assert_eq!(
            split_meeting(&["meetings-cpo"]),
            Ok((vec!["meetings-cpo"], None))
        );
    }

    #[test]
    fn two_meetings_is_an_error() {
        let error = split_meeting(&["meeting-cpo", "meeting-retro"]).unwrap_err();

        assert_eq!(
            error.to_string(),
            "@meeting-cpo and @meeting-retro are both meetings; a todo belongs to one"
        );
    }

    #[test]
    fn finds_meetings_by_part_of_their_title() {
        let week = week();

        assert_eq!(
            titles_and_days(&matching(&week, &search("cpo"))),
            [("CPO Meeting".to_string(), day(2))]
        );
        assert_eq!(
            titles_and_days(&matching(&week, &search("scrum"))),
            [
                ("Scrum Mobility".to_string(), day(7)),
                ("Scrum Mobility".to_string(), day(14)),
            ]
        );
    }

    #[test]
    fn forgives_a_typo_when_nothing_contains_the_search() {
        let week = week();

        assert_eq!(titles_and_days(&matching(&week, &search("scrm"))).len(), 2);
        assert!(matching(&week, &search("retro")).is_empty());
    }

    #[test]
    fn without_a_search_every_meeting_comes_in_order() {
        let week = week();

        assert_eq!(
            titles_and_days(&matching(&week, &MeetingQuery { search: None })),
            [
                ("CPO Meeting".to_string(), day(2)),
                ("Team meeting".to_string(), day(2)),
                ("Scrum Mobility".to_string(), day(7)),
                ("Scrum Mobility".to_string(), day(14)),
            ]
        );
    }
}
