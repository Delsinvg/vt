use std::cmp::Ordering;
use std::io::{self, Write};

use chrono::NaiveDate;

use super::{in_notes_matching, note_title, open_todos, repeat_label};
use crate::appointments::{Planned, Schedule, When};
use crate::dates::Period;
use crate::output::Style;
use crate::vault::VaultTodo;

const OVERDUE: &str = "overdue";
const TODAY: &str = "today";
const ALL_DAY: &str = "all day";
const LABEL_WIDTH: usize = 7;
const TIME_WIDTH: usize = 11;
const TIME_FORMAT: &str = "%H:%M";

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
    today: NaiveDate,
    style: Style,
    out: &mut impl Write,
) -> io::Result<()> {
    let mut entries: Vec<(NaiveDate, Entry)> = in_notes_matching(open_todos(todos), project)
        .into_iter()
        .filter_map(|found| found.todo.due.map(|due| (due, Entry::Todo(found))))
        .collect();
    for planned in &schedule.planned {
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
        writeln!(out, "No open todos with a due date")?;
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
        let line = match entry {
            Entry::Appointment(planned) => appointment_line(planned, style),
            Entry::Todo(found) => todo_line(found, style),
        };
        writeln!(out, "{date}  {label}  {line}")?;
    }
    for problem in &schedule.problems {
        writeln!(out, "{problem}")?;
    }
    Ok(())
}

fn appointment_line(planned: &Planned, style: Style) -> String {
    let time = match planned.appointment.when {
        When::AllDay { .. } => ALL_DAY.to_string(),
        When::Timed { start, end } if start == end => start.format(TIME_FORMAT).to_string(),
        When::Timed { start, end } => {
            format!("{}-{}", start.format(TIME_FORMAT), end.format(TIME_FORMAT))
        }
    };
    format!(
        "{time:<TIME_WIDTH$}  {}  {}",
        planned.appointment.title,
        style.dim(&format!("({})", planned.calendar))
    )
}

fn todo_line(found: &VaultTodo, style: Style) -> String {
    let repeats = match found.todo.recurrence.as_deref() {
        Some(rule) => format!("  {}", repeat_label(rule, style)),
        None => String::new(),
    };
    format!(
        "{}{repeats}  {}",
        style.links(&found.todo.text),
        style.dim(&format!("({})", note_title(found)))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appointments::Appointment;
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
        render_with(todos, &Schedule::default(), project)
    }

    fn render_with(todos: &[VaultTodo], schedule: &Schedule, project: Option<&str>) -> String {
        let mut out = Vec::new();
        agenda(
            todos,
            schedule,
            &friday_and_saturday(),
            project,
            friday(),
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
            render_with(&sample(), &schedule, None),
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
            render_with(&[], &schedule, None),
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
            render_with(&sample(), &schedule, Some("garden")),
            "2026-11-27           Water the plants  🔁 every 3 days  (Garden)\n\
             Could not load calendar 'werk': no answer within 5 seconds\n"
        );
    }
}
