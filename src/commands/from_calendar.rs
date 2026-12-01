use std::collections::HashSet;
use std::io::{self, Write};
use std::path::Path;

use chrono::{Days, NaiveDate};

use super::{appointment_option, plain};
use crate::appointments::{Planned, Schedule};
use crate::dates::Period;
use crate::inbox::NewTodo;
use crate::meeting::link_to;
use crate::picker::Prompt;
use crate::vault::{Vault, VaultTodo};

const DAYS_TO_PICK_FROM: u64 = 7;
const QUESTION: &str = "Which appointments should become a todo?";
const NOTHING_NEW: &str = "Nothing in your calendars for the coming week that is not a todo yet";
const NEEDS_A_TERMINAL: &str =
    "vt inbox --calendar lets you pick from a list, so it needs a terminal";

pub fn days_to_pick_from(today: NaiveDate) -> Period {
    Period {
        from: today,
        until: today + Days::new(DAYS_TO_PICK_FROM - 1),
    }
}

struct Candidate<'a> {
    due: NaiveDate,
    planned: &'a Planned,
}

impl Candidate<'_> {
    fn title(&self) -> &str {
        &self.planned.appointment.title
    }

    fn option(&self) -> String {
        appointment_option(self.due, self.planned)
    }

    fn todo(&self) -> NewTodo {
        NewTodo {
            text: self.title().to_string(),
            due: Some(self.due),
            recurrence: None,
            project: None,
            meeting: Some(link_to(self.planned)),
        }
    }
}

pub fn add_from_calendar(
    vault: &Vault,
    inbox: &Path,
    schedule: &Schedule,
    today: NaiveDate,
    prompt: &mut impl Prompt,
    out: &mut impl Write,
) -> io::Result<()> {
    for problem in &schedule.problems {
        writeln!(out, "{problem}")?;
    }

    let candidates = not_yet_todos(&schedule.planned, &vault.todos()?, today);
    if candidates.is_empty() {
        return writeln!(out, "{NOTHING_NEW}");
    }
    if !prompt.interactive() {
        return Err(io::Error::other(NEEDS_A_TERMINAL));
    }

    let options = candidates.iter().map(Candidate::option).collect();
    for index in prompt.pick_many(QUESTION, options)? {
        let todo = candidates[index].todo();
        vault.append_line(inbox, &todo.line())?;
        writeln!(
            out,
            "Added to inbox: {} (due {})",
            plain(&todo.text),
            candidates[index].due
        )?;
    }
    Ok(())
}

fn not_yet_todos<'a>(
    planned: &'a [Planned],
    todos: &[VaultTodo],
    today: NaiveDate,
) -> Vec<Candidate<'a>> {
    let mut taken: HashSet<(String, NaiveDate)> = todos
        .iter()
        .filter_map(|found| Some((found.todo.text.clone(), found.todo.due?)))
        .collect();
    let linked: HashSet<(String, NaiveDate)> = todos
        .iter()
        .filter_map(|found| {
            let link = found.todo.meeting.as_ref()?;
            Some((link.title.clone(), link.day))
        })
        .collect();

    let mut candidates: Vec<Candidate> = planned
        .iter()
        .map(|planned| Candidate {
            due: planned.appointment.when.first_day().max(today),
            planned,
        })
        .collect();
    candidates.sort_by(|left, right| {
        (
            left.due,
            left.planned.appointment.when.starting_time(),
            left.title(),
        )
            .cmp(&(
                right.due,
                right.planned.appointment.when.starting_time(),
                right.title(),
            ))
    });
    candidates.retain(|candidate| {
        let link = link_to(candidate.planned);
        !linked.contains(&(link.title, link.day))
            && taken.insert((candidate.title().to_string(), candidate.due))
    });
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appointments::{Appointment, When};
    use crate::picker::ScriptedPrompt;
    use std::fs;
    use tempfile::TempDir;

    fn day(on: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, on).unwrap()
    }

    fn today() -> NaiveDate {
        day(1)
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

    fn on(day: NaiveDate) -> When {
        When::AllDay {
            first: day,
            last: day,
        }
    }

    fn at(on: u32, hour: u32) -> When {
        let start = day(on).and_hms_opt(hour, 0, 0).unwrap();
        When::Timed {
            start,
            end: start + chrono::TimeDelta::hours(1),
        }
    }

    fn schedule() -> Schedule {
        Schedule {
            planned: vec![
                planned("werk", "Demo", at(3, 10)),
                planned("thuis", "Tandarts bellen", on(day(2))),
                planned("werk", "Stand-up", at(1, 9)),
                planned(
                    "thuis",
                    "Verlof",
                    When::AllDay {
                        first: NaiveDate::from_ymd_opt(2026, 11, 29).unwrap(),
                        last: day(4),
                    },
                ),
            ],
            problems: Vec::new(),
        }
    }

    struct Picked {
        inbox: String,
        out: String,
        shown: Vec<String>,
    }

    fn pick(
        notes: &[(&str, &str)],
        schedule: &Schedule,
        prompt: &mut ScriptedPrompt,
    ) -> io::Result<Picked> {
        let directory = TempDir::new().unwrap();
        for (name, content) in notes {
            fs::write(directory.path().join(name), content).unwrap();
        }
        let mut out = Vec::new();
        add_from_calendar(
            &Vault::new(directory.path()),
            Path::new("Inbox.md"),
            schedule,
            today(),
            prompt,
            &mut out,
        )?;
        Ok(Picked {
            inbox: fs::read_to_string(directory.path().join("Inbox.md")).unwrap_or_default(),
            out: String::from_utf8(out).unwrap(),
            shown: prompt.shown_options.clone(),
        })
    }

    #[test]
    fn offers_the_appointments_in_order_and_adds_the_picked_ones_to_the_inbox() {
        let mut prompt = ScriptedPrompt::picking(vec![0, 2], None, true);

        let picked = pick(&[("Inbox.md", "# Inbox\n")], &schedule(), &mut prompt).unwrap();

        assert_eq!(
            picked.shown,
            [
                "2026-12-01  all day  Verlof  (thuis)",
                "2026-12-01  09:00-10:00  Stand-up  (werk)",
                "2026-12-02  all day  Tandarts bellen  (thuis)",
                "2026-12-03  10:00-11:00  Demo  (werk)",
            ]
        );
        assert_eq!(
            picked.inbox,
            "# Inbox\n- [ ] Verlof [meeting:: Verlof 2026-11-29] 📅 2026-12-01\n- [ ] Tandarts bellen [meeting:: Tandarts bellen 2026-12-02] 📅 2026-12-02\n"
        );
        assert_eq!(
            picked.out,
            "Added to inbox: Verlof (due 2026-12-01)\n\
             Added to inbox: Tandarts bellen (due 2026-12-02)\n"
        );
    }

    #[test]
    fn leaves_out_what_is_already_a_todo_even_when_checked_off_or_archived() {
        let mut prompt = ScriptedPrompt::picking(Vec::new(), None, true);

        let picked = pick(
            &[
                ("Inbox.md", "- [ ] Tandarts bellen 📅 2026-12-02\n"),
                (
                    "Werk archive.md",
                    "# Werk\n- [x] Demo 📅 2026-12-03 ✅ 2026-11-28\n",
                ),
                ("Werk.md", "- [x] Stand-up 📅 2026-11-30\n"),
            ],
            &schedule(),
            &mut prompt,
        )
        .unwrap();

        assert_eq!(
            picked.shown,
            [
                "2026-12-01  all day  Verlof  (thuis)",
                "2026-12-01  09:00-10:00  Stand-up  (werk)",
            ]
        );
    }

    #[test]
    fn offers_the_same_appointment_in_two_calendars_once() {
        let mut prompt = ScriptedPrompt::picking(Vec::new(), None, true);
        let schedule = Schedule {
            planned: vec![
                planned("werk", "Kerstfeest", on(day(18))),
                planned("thuis", "Kerstfeest", on(day(18))),
            ],
            problems: Vec::new(),
        };

        let picked = pick(&[], &schedule, &mut prompt).unwrap();

        assert_eq!(picked.shown, ["2026-12-18  all day  Kerstfeest  (werk)"]);
    }

    #[test]
    fn says_so_when_everything_is_a_todo_already() {
        let mut prompt = ScriptedPrompt::picking(Vec::new(), None, true);
        let schedule = Schedule {
            planned: vec![planned("thuis", "Tandarts bellen", on(day(2)))],
            problems: vec![
                "Could not load calendar 'werk': no answer within 5 seconds".to_string(),
            ],
        };

        let picked = pick(
            &[("Inbox.md", "- [ ] Tandarts bellen 📅 2026-12-02\n")],
            &schedule,
            &mut prompt,
        )
        .unwrap();

        assert_eq!(
            picked.out,
            "Could not load calendar 'werk': no answer within 5 seconds\n\
             Nothing in your calendars for the coming week that is not a todo yet\n"
        );
        assert!(picked.shown.is_empty());
    }

    #[test]
    fn cancelling_the_picker_adds_nothing() {
        let mut prompt = ScriptedPrompt::picking(Vec::new(), None, true);

        let picked = pick(&[("Inbox.md", "# Inbox\n")], &schedule(), &mut prompt).unwrap();

        assert_eq!(picked.inbox, "# Inbox\n");
        assert_eq!(picked.out, "");
    }

    #[test]
    fn picking_needs_a_terminal() {
        let mut prompt = ScriptedPrompt::non_interactive();

        let error = pick(&[], &schedule(), &mut prompt).err().unwrap();

        assert_eq!(
            error.to_string(),
            "vt inbox --calendar lets you pick from a list, so it needs a terminal"
        );
    }

    #[test]
    fn a_week_to_pick_from_starts_today() {
        assert_eq!(
            days_to_pick_from(today()),
            Period {
                from: day(1),
                until: day(7),
            }
        );
    }

    #[test]
    fn leaves_out_a_meeting_that_already_has_a_todo_with_other_text() {
        let mut prompt = ScriptedPrompt::picking(Vec::new(), None, true);

        let picked = pick(
            &[(
                "Inbox.md",
                "- [ ] Slides maken [meeting:: Demo 2026-12-03] 📅 2026-12-02\n",
            )],
            &schedule(),
            &mut prompt,
        )
        .unwrap();

        assert!(
            !picked.shown.iter().any(|option| option.contains("Demo")),
            "{:?}",
            picked.shown
        );
        assert_eq!(picked.shown.len(), 3);
    }
}
