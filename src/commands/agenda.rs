use std::cmp::Ordering;
use std::io::{self, Write};

use chrono::NaiveDate;

use super::{in_notes_matching, meeting_label, note_title, open_todos, repeat_label};
use crate::appointments::{Planned, Schedule};
use crate::dates::Period;
use crate::output::Style;
use crate::todo::MeetingLink;
use crate::vault::VaultTodo;

const OVERDUE: &str = "overdue";
const TODAY: &str = "today";
const NO_TODOS: &str = "No open todos with a due date";
const DATE_WIDTH: usize = 10;
const LABEL_WIDTH: usize = 7;
const TIME_WIDTH: usize = 11;
const COLUMN_GAP: usize = 2;
const UNDER_A_MEETING: usize =
    DATE_WIDTH + COLUMN_GAP + LABEL_WIDTH + COLUMN_GAP + TIME_WIDTH + COLUMN_GAP;
const BULLET: &str = "○";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Showing {
    Todos,
    Meetings,
    Both,
}

impl Showing {
    pub fn from_flags(meetings: bool, todos: bool) -> Self {
        match (meetings, todos) {
            (true, true) => Self::Both,
            (true, false) => Self::Meetings,
            (false, _) => Self::Todos,
        }
    }

    pub fn meetings(self) -> bool {
        self != Self::Todos
    }

    fn todos(self) -> bool {
        self != Self::Meetings
    }

    fn nothing(self, shown_days: &Period) -> String {
        let no_appointments = format!(
            "no appointments from {} to {}",
            shown_days.from, shown_days.until
        );
        match self {
            Self::Todos => NO_TODOS.to_string(),
            Self::Meetings => capitalized(&no_appointments),
            Self::Both => format!("{NO_TODOS} and {no_appointments}"),
        }
    }
}

fn capitalized(text: &str) -> String {
    let mut characters = text.chars();
    characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default()
}

enum Entry<'a> {
    Appointment(&'a Planned),
    Todo(&'a VaultTodo),
}

impl Entry<'_> {
    fn order_within_a_day(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Appointment(left), Self::Appointment(right)) => (
                left.appointment.when.starting_time(),
                &left.appointment.title,
            )
                .cmp(&(
                    right.appointment.when.starting_time(),
                    &right.appointment.title,
                )),
            (Self::Appointment(_), Self::Todo(_)) => Ordering::Less,
            (Self::Todo(_), Self::Appointment(_)) => Ordering::Greater,
            (Self::Todo(left), Self::Todo(right)) => {
                (&left.note, left.line).cmp(&(&right.note, right.line))
            }
        }
    }
}

pub fn agenda(
    todos: &[VaultTodo],
    schedule: &Schedule,
    shown_days: &Period,
    project: Option<&str>,
    showing: Showing,
    style: Style,
    out: &mut impl Write,
) -> io::Result<()> {
    let today = shown_days.from;
    let open = if showing.todos() {
        in_notes_matching(open_todos(todos), project)
    } else {
        Vec::new()
    };
    let planned = if showing.meetings() {
        schedule.planned.as_slice()
    } else {
        &[]
    };
    let shown_under_its_meeting = |found: &VaultTodo| {
        found.todo.meeting.as_ref().is_some_and(|link| {
            link.day >= shown_days.from
                && link.day <= shown_days.until
                && found.todo.due.is_none_or(|due| due == link.day)
                && planned.iter().any(|planned| is_for(link, planned))
        })
    };

    let mut entries: Vec<(NaiveDate, Entry)> = open
        .iter()
        .filter(|found| !shown_under_its_meeting(found))
        .filter_map(|found| found.todo.due.map(|due| (due, Entry::Todo(found))))
        .collect();
    for planned in planned {
        entries.extend(
            shown_days
                .from
                .iter_days()
                .take_while(|day| *day <= shown_days.until)
                .filter(|day| planned.appointment.when.covers(*day))
                .map(|day| (day, Entry::Appointment(planned))),
        );
    }
    entries.sort_by(|(left_day, left), (right_day, right)| {
        left_day
            .cmp(right_day)
            .then_with(|| left.order_within_a_day(right))
    });

    if entries.is_empty() {
        writeln!(out, "{}", showing.nothing(shown_days))?;
    }
    for (day, entry) in entries {
        let date = day.to_string();
        let (date, label) = match day.cmp(&today) {
            Ordering::Less => (
                style.overdue(&date),
                style.overdue(&format!("{OVERDUE:<LABEL_WIDTH$}")),
            ),
            Ordering::Equal => (
                style.due_today(&date),
                style.due_today(&format!("{TODAY:<LABEL_WIDTH$}")),
            ),
            Ordering::Greater => (date, " ".repeat(LABEL_WIDTH)),
        };
        match entry {
            Entry::Appointment(planned) => {
                writeln!(out, "{date}  {label}  {}", appointment_line(planned, style))?;
                if day == planned.appointment.when.first_day() {
                    write_preparations(&open, planned, style, out)?;
                }
            }
            Entry::Todo(found) => writeln!(out, "{date}  {label}  {}", todo_line(found, style))?,
        }
    }
    for problem in &schedule.problems {
        writeln!(out, "{problem}")?;
    }
    Ok(())
}

fn is_for(link: &MeetingLink, planned: &Planned) -> bool {
    link.title == planned.appointment.title && link.day == planned.appointment.when.first_day()
}

fn write_preparations(
    open: &[&VaultTodo],
    planned: &Planned,
    style: Style,
    out: &mut impl Write,
) -> io::Result<()> {
    let indent = " ".repeat(UNDER_A_MEETING);
    for found in open.iter().filter(|found| {
        found
            .todo
            .meeting
            .as_ref()
            .is_some_and(|link| is_for(link, planned))
    }) {
        writeln!(
            out,
            "{indent}{BULLET} {}  {}",
            style.links(&found.todo.text),
            style.dim(&format!("({})", note_title(found)))
        )?;
    }
    Ok(())
}

fn appointment_line(planned: &Planned, style: Style) -> String {
    format!(
        "{:<TIME_WIDTH$}  {}  {}",
        planned.appointment.when.clock(),
        planned.appointment.title,
        style.dim(&format!("({})", planned.calendar))
    )
}

fn todo_line(found: &VaultTodo, style: Style) -> String {
    let repeats = match found.todo.recurrence.as_deref() {
        Some(rule) => format!("  {}", repeat_label(rule, style)),
        None => String::new(),
    };
    let meeting = match &found.todo.meeting {
        Some(link) => format!("  {}", meeting_label(link, style)),
        None => String::new(),
    };
    format!(
        "{}{repeats}{meeting}  {}",
        style.links(&found.todo.text),
        style.dim(&format!("({})", note_title(found)))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appointments::{Appointment, When};
    use crate::todo::Todo;
    use std::path::PathBuf;

    const PLAIN: Style = Style { terminal: false };

    fn friday() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 20).unwrap()
    }

    fn day(on: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, on).unwrap()
    }

    fn friday_and_saturday() -> Period {
        Period {
            from: friday(),
            until: day(21),
        }
    }

    fn planned(calendar: &str, title: &str, when: When) -> Planned {
        Planned {
            calendar: calendar.to_string(),
            appointment: Appointment {
                title: title.to_string(),
                when,
            },
        }
    }

    fn timed(on: u32, from: (u32, u32), until: (u32, u32)) -> When {
        When::Timed {
            start: day(on).and_hms_opt(from.0, from.1, 0).unwrap(),
            end: day(on).and_hms_opt(until.0, until.1, 0).unwrap(),
        }
    }

    fn found(note: &str, line: &str) -> VaultTodo {
        VaultTodo {
            note: PathBuf::from(note),
            line: 1,
            headings: Vec::new(),
            todo: Todo::parse(line).unwrap(),
        }
    }

    fn render(todos: &[VaultTodo], project: Option<&str>) -> String {
        render_with(todos, &Schedule::default(), project, Showing::Todos)
    }

    fn render_with(
        todos: &[VaultTodo],
        schedule: &Schedule,
        project: Option<&str>,
        showing: Showing,
    ) -> String {
        let mut out = Vec::new();
        agenda(
            todos,
            schedule,
            &friday_and_saturday(),
            project,
            showing,
            PLAIN,
            &mut out,
        )
        .unwrap();
        String::from_utf8(out).unwrap()
    }

    fn sample() -> Vec<VaultTodo> {
        vec![
            found(
                "Projects/Garden/Garden.md",
                "- [ ] Water the plants 🔁 every 3 days 📅 2026-11-27",
            ),
            found("Inbox.md", "- [ ] Call the plumber 📅 2026-11-20"),
            found("Inbox.md", "- [ ] Buy milk"),
            found(
                "Projects/Kitchen/Kitchen.md",
                "- [ ] Fix the tap 📅 2026-11-18",
            ),
            found("Inbox.md", "- [x] Pay the bill 📅 2026-11-10 ✅ 2026-11-09"),
        ]
    }

    #[test]
    fn lists_open_dated_todos_earliest_first_with_labels() {
        assert_eq!(
            render(&sample(), None),
            "2026-11-18  overdue  Fix the tap  (Kitchen)\n\
             2026-11-20  today    Call the plumber  (Inbox)\n\
             2026-11-27           Water the plants  🔁 every 3 days  (Garden)\n"
        );
    }

    #[test]
    fn can_be_limited_to_one_project() {
        assert_eq!(
            render(&sample(), Some("garden")),
            "2026-11-27           Water the plants  🔁 every 3 days  (Garden)\n"
        );
    }

    #[test]
    fn says_so_when_nothing_has_a_date() {
        let todos = vec![found("Inbox.md", "- [ ] Buy milk")];

        assert_eq!(render(&todos, None), "No open todos with a due date\n");
    }

    #[test]
    fn puts_the_appointments_of_a_day_before_its_todos() {
        let schedule = Schedule {
            planned: vec![
                planned("werk", "Demo", timed(21, (10, 0), (11, 0))),
                planned("werk", "Stand-up", timed(20, (9, 30), (9, 45))),
                planned(
                    "thuis",
                    "Verlof",
                    When::AllDay {
                        first: day(19),
                        last: day(23),
                    },
                ),
                planned("thuis", "Bakker", timed(20, (8, 0), (8, 0))),
            ],
            problems: Vec::new(),
        };

        assert_eq!(
            render_with(&sample(), &schedule, None, Showing::Both),
            "2026-11-18  overdue  Fix the tap  (Kitchen)\n\
             2026-11-20  today    all day      Verlof  (thuis)\n\
             2026-11-20  today    08:00        Bakker  (thuis)\n\
             2026-11-20  today    09:30-09:45  Stand-up  (werk)\n\
             2026-11-20  today    Call the plumber  (Inbox)\n\
             2026-11-21           all day      Verlof  (thuis)\n\
             2026-11-21           10:00-11:00  Demo  (werk)\n\
             2026-11-27           Water the plants  🔁 every 3 days  (Garden)\n"
        );
    }

    #[test]
    fn shows_a_meeting_through_the_night_on_both_days() {
        let schedule = Schedule {
            planned: vec![planned(
                "werk",
                "Migratie",
                When::Timed {
                    start: day(20).and_hms_opt(22, 0, 0).unwrap(),
                    end: day(21).and_hms_opt(2, 0, 0).unwrap(),
                },
            )],
            problems: Vec::new(),
        };

        assert_eq!(
            render_with(&[], &schedule, None, Showing::Both),
            "2026-11-20  today    22:00-02:00  Migratie  (werk)\n\
             2026-11-21           22:00-02:00  Migratie  (werk)\n"
        );
    }

    #[test]
    fn ends_with_what_went_wrong_with_a_calendar() {
        let schedule = Schedule {
            planned: Vec::new(),
            problems: vec![
                "Could not load calendar 'werk': no answer within 5 seconds".to_string(),
            ],
        };

        assert_eq!(
            render_with(&sample(), &schedule, Some("garden"), Showing::Both),
            "2026-11-27           Water the plants  🔁 every 3 days  (Garden)\n\
             Could not load calendar 'werk': no answer within 5 seconds\n"
        );
    }

    fn busy_friday() -> Schedule {
        Schedule {
            planned: vec![planned("werk", "Stand-up", timed(20, (9, 30), (9, 45)))],
            problems: Vec::new(),
        }
    }

    #[test]
    fn shows_only_the_todos_unless_meetings_are_asked_for() {
        assert_eq!(
            render_with(&sample(), &busy_friday(), Some("kitchen"), Showing::Todos),
            "2026-11-18  overdue  Fix the tap  (Kitchen)\n"
        );
    }

    #[test]
    fn shows_only_the_meetings_when_asked_for_them_alone() {
        assert_eq!(
            render_with(&sample(), &busy_friday(), None, Showing::Meetings),
            "2026-11-20  today    09:30-09:45  Stand-up  (werk)\n"
        );
    }

    #[test]
    fn says_what_it_looked_for_when_there_is_nothing() {
        let empty = Schedule::default();

        assert_eq!(
            render_with(&[], &empty, None, Showing::Meetings),
            "No appointments from 2026-11-20 to 2026-11-21\n"
        );
        assert_eq!(
            render_with(&[], &empty, None, Showing::Both),
            "No open todos with a due date and no appointments from 2026-11-20 to 2026-11-21\n"
        );
    }

    #[test]
    fn the_flags_choose_what_to_show() {
        assert_eq!(Showing::from_flags(false, false), Showing::Todos);
        assert_eq!(Showing::from_flags(false, true), Showing::Todos);
        assert_eq!(Showing::from_flags(true, false), Showing::Meetings);
        assert_eq!(Showing::from_flags(true, true), Showing::Both);
    }

    fn cpo_on_saturday() -> Schedule {
        Schedule {
            planned: vec![
                planned("werk", "CPO Meeting", timed(21, (13, 0), (14, 0))),
                planned("werk", "Stand-up", timed(20, (9, 30), (9, 45))),
            ],
            problems: Vec::new(),
        }
    }

    fn preparations() -> Vec<VaultTodo> {
        vec![
            found(
                "Inbox.md",
                "- [ ] Presentatie voorbereiden [meeting:: CPO Meeting 2026-11-21] 📅 2026-11-21",
            ),
            found(
                "Projects/MyEV/MyEV.md",
                "- [ ] Cijfers opvragen [meeting:: CPO Meeting 2026-11-21] 📅 2026-11-20",
            ),
            found(
                "Inbox.md",
                "- [x] Zaal boeken [meeting:: CPO Meeting 2026-11-21] 📅 2026-11-21 ✅ 2026-11-19",
            ),
        ]
    }

    #[test]
    fn puts_the_todos_for_a_meeting_under_it_and_an_earlier_one_on_its_own_day_too() {
        assert_eq!(
            render_with(&preparations(), &cpo_on_saturday(), None, Showing::Both),
            "2026-11-20  today    09:30-09:45  Stand-up  (werk)\n\
             2026-11-20  today    Cijfers opvragen  → CPO Meeting  (MyEV)\n\
             2026-11-21           13:00-14:00  CPO Meeting  (werk)\n\
             \x20                                 ○ Presentatie voorbereiden  (Inbox)\n\
             \x20                                 ○ Cijfers opvragen  (MyEV)\n"
        );
    }

    #[test]
    fn names_the_meeting_of_a_todo_when_meetings_are_not_shown() {
        assert_eq!(
            render_with(&preparations(), &cpo_on_saturday(), None, Showing::Todos),
            "2026-11-20  today    Cijfers opvragen  → CPO Meeting  (MyEV)\n\
             2026-11-21           Presentatie voorbereiden  → CPO Meeting  (Inbox)\n"
        );
    }

    #[test]
    fn a_todo_for_a_meeting_that_is_not_in_the_calendars_keeps_its_own_day() {
        let todos = vec![found(
            "Inbox.md",
            "- [ ] Notities delen [meeting:: Retro 2026-11-21] 📅 2026-11-21",
        )];

        assert_eq!(
            render_with(&todos, &cpo_on_saturday(), None, Showing::Both),
            "2026-11-20  today    09:30-09:45  Stand-up  (werk)\n\
             2026-11-21           13:00-14:00  CPO Meeting  (werk)\n\
             2026-11-21           Notities delen  → Retro  (Inbox)\n"
        );
    }
}
