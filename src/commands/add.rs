use std::error::Error;
use std::io::Write;

use super::choose::{choose_meeting, choose_project};
use super::{Planning, plain, title_of};
use crate::config::Layout;
use crate::inbox::{self, NewTodo};
use crate::picker::Prompt;
use crate::vault::Vault;

pub fn add_todo(
    vault: &Vault,
    layout: &Layout,
    words: &[String],
    planning: &Planning,
    prompt: &mut impl Prompt,
    out: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let (mut todo, meeting) = inbox::compose(words, planning.calendar)?;
    if let Some(query) = meeting {
        let Some(link) = choose_meeting(&query, planning, prompt)? else {
            writeln!(out, "No meeting chosen, so nothing was added")?;
            return Ok(());
        };
        todo.due = todo.due.or(Some(link.day));
        todo.meeting = Some(link);
    }

    if let Some(query) = &todo.project {
        let projects = vault.notes_with_section(&layout.section_heading)?;
        match choose_project(&projects, Some(query), prompt) {
            Ok(Some(note)) => {
                vault.add_to_section(note, &layout.section_heading, &todo.line())?;
                return report(out, &title_of(note), &todo);
            }
            Ok(None) => writeln!(out, "No project chosen, so it goes to the inbox")?,
            Err(reason) => writeln!(out, "{reason}, so it goes to the inbox")?,
        }
    }

    vault.append_line(&layout.inbox, &todo.line())?;
    report(out, "inbox", &todo)
}

fn report(out: &mut impl Write, place: &str, todo: &NewTodo) -> Result<(), Box<dyn Error>> {
    let text = plain(&todo.text);
    let details: Vec<String> = [
        todo.due.map(|due| format!("due {due}")),
        todo.recurrence
            .map(|recurrence| format!("repeats {recurrence}")),
        todo.meeting
            .as_ref()
            .map(|link| format!("for {}", link.title)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if details.is_empty() {
        writeln!(out, "Added to {place}: {text}")?;
    } else {
        writeln!(out, "Added to {place}: {text} ({})", details.join(", "))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appointments::{Appointment, Planned, Schedule, When};
    use crate::dates::Calendar;
    use crate::picker::ScriptedPrompt;
    use chrono::NaiveDate;
    use std::fs;
    use std::path::PathBuf;
    use tempfile::TempDir;

    fn friday() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 20).unwrap()
    }

    fn standup(on: u32) -> Planned {
        let start = NaiveDate::from_ymd_opt(2026, 11, on)
            .unwrap()
            .and_hms_opt(9, 30, 0)
            .unwrap();
        Planned {
            calendar: "werk".to_string(),
            appointment: Appointment {
                title: "Stand-up".to_string(),
                when: When::Timed { start, end: start },
            },
        }
    }

    fn meetings() -> std::io::Result<Schedule> {
        let start = NaiveDate::from_ymd_opt(2026, 11, 24)
            .unwrap()
            .and_hms_opt(13, 0, 0)
            .unwrap();
        Ok(Schedule {
            planned: vec![
                Planned {
                    calendar: "werk".to_string(),
                    appointment: Appointment {
                        title: "CPO Meeting".to_string(),
                        when: When::Timed { start, end: start },
                    },
                },
                standup(23),
                standup(30),
            ],
            problems: Vec::new(),
        })
    }

    fn layout() -> Layout {
        Layout {
            inbox: PathBuf::from("Inbox.md"),
            section_heading: "## Tasks".to_string(),
            agent_heading: "## Agent".to_string(),
        }
    }

    fn add(text: &str) -> (TempDir, String) {
        let directory = TempDir::new().unwrap();
        fs::write(directory.path().join("Inbox.md"), "# Inbox\n").unwrap();
        fs::write(directory.path().join("Garden.md"), "# Garden\n## Tasks\n").unwrap();
        let words: Vec<String> = text.split_whitespace().map(String::from).collect();

        let mut out = Vec::new();
        add_todo(
            &Vault::new(directory.path()),
            &layout(),
            &words,
            &Planning {
                calendar: &Calendar::on(friday()),
                upcoming_meetings: &meetings,
            },
            &mut ScriptedPrompt::non_interactive(),
            &mut out,
        )
        .unwrap();
        (directory, String::from_utf8(out).unwrap())
    }

    fn read(directory: &TempDir, note: &str) -> String {
        fs::read_to_string(directory.path().join(note)).unwrap()
    }

    #[test]
    fn without_a_project_the_todo_goes_to_the_inbox() {
        let (directory, printed) = add("Call the plumber");

        assert_eq!(
            read(&directory, "Inbox.md"),
            "# Inbox\n- [ ] Call the plumber\n"
        );
        assert_eq!(printed, "Added to inbox: Call the plumber\n");
    }

    #[test]
    fn with_a_project_the_todo_goes_to_its_section() {
        let (directory, printed) = add("Rake the leaves +garden @friday");

        assert_eq!(
            read(&directory, "Garden.md"),
            "# Garden\n## Tasks\n\n- [ ] Rake the leaves 📅 2026-11-27\n"
        );
        assert_eq!(read(&directory, "Inbox.md"), "# Inbox\n");
        assert_eq!(
            printed,
            "Added to Garden: Rake the leaves (due 2026-11-27)\n"
        );
    }

    #[test]
    fn an_unknown_project_falls_back_to_the_inbox() {
        let (directory, printed) = add("Fix the roof +attic");

        assert_eq!(
            read(&directory, "Inbox.md"),
            "# Inbox\n- [ ] Fix the roof\n"
        );
        assert_eq!(
            printed,
            "no project matches 'attic', so it goes to the inbox\nAdded to inbox: Fix the roof\n"
        );
    }

    #[test]
    fn a_repeating_todo_says_how_it_repeats() {
        let (directory, printed) = add("Send the report @every-friday");

        assert_eq!(
            read(&directory, "Inbox.md"),
            "# Inbox\n- [ ] Send the report 🔁 every week 📅 2026-11-27\n"
        );
        assert_eq!(
            printed,
            "Added to inbox: Send the report (due 2026-11-27, repeats every week)\n"
        );
    }

    #[test]
    fn a_cancelled_project_choice_falls_back_to_the_inbox() {
        let directory = TempDir::new().unwrap();
        fs::write(directory.path().join("Inbox.md"), "# Inbox\n").unwrap();
        fs::write(directory.path().join("Garden.md"), "# Garden\n## Tasks\n").unwrap();
        fs::write(directory.path().join("Garage.md"), "# Garage\n## Tasks\n").unwrap();
        let words: Vec<String> = ["Fix", "the", "door", "+ga"].map(String::from).to_vec();

        let mut out = Vec::new();
        add_todo(
            &Vault::new(directory.path()),
            &layout(),
            &words,
            &Planning {
                calendar: &Calendar::on(friday()),
                upcoming_meetings: &meetings,
            },
            &mut ScriptedPrompt::picking(vec![], None, true),
            &mut out,
        )
        .unwrap();

        assert_eq!(
            read(&directory, "Inbox.md"),
            "# Inbox\n- [ ] Fix the door\n"
        );
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "No project chosen, so it goes to the inbox\nAdded to inbox: Fix the door\n"
        );
    }

    fn add_picking(text: &str, prompt: &mut ScriptedPrompt) -> (TempDir, String) {
        let directory = TempDir::new().unwrap();
        fs::write(directory.path().join("Inbox.md"), "# Inbox\n").unwrap();
        let words: Vec<String> = text.split_whitespace().map(String::from).collect();

        let mut out = Vec::new();
        add_todo(
            &Vault::new(directory.path()),
            &layout(),
            &words,
            &Planning {
                calendar: &Calendar::on(friday()),
                upcoming_meetings: &meetings,
            },
            prompt,
            &mut out,
        )
        .unwrap();
        (directory, String::from_utf8(out).unwrap())
    }

    #[test]
    fn a_meeting_word_links_the_todo_and_dates_it_on_the_meeting_day() {
        let (directory, printed) = add("Presentatie voorbereiden @meeting-cpo");

        assert_eq!(
            read(&directory, "Inbox.md"),
            "# Inbox\n- [ ] Presentatie voorbereiden [meeting:: CPO Meeting 2026-11-24] 📅 2026-11-24\n"
        );
        assert_eq!(
            printed,
            "Added to inbox: Presentatie voorbereiden (due 2026-11-24, for CPO Meeting)\n"
        );
    }

    #[test]
    fn a_date_next_to_a_meeting_sets_the_due_date() {
        let (directory, _) = add("Slides nalezen @monday @meeting-cpo +garden");

        assert_eq!(
            read(&directory, "Garden.md"),
            "# Garden\n## Tasks\n\n- [ ] Slides nalezen [meeting:: CPO Meeting 2026-11-24] 📅 2026-11-23\n"
        );
    }

    #[test]
    fn several_matching_meetings_are_offered_to_pick_from() {
        let mut prompt = ScriptedPrompt::non_interactive().choosing(1);
        prompt.interactive = true;

        let (directory, _) = add_picking("Demo klaarzetten @meeting-stand", &mut prompt);

        assert_eq!(
            prompt.shown_options,
            [
                "2026-11-23  09:30  Stand-up  (werk)",
                "2026-11-30  09:30  Stand-up  (werk)",
            ]
        );
        assert_eq!(
            read(&directory, "Inbox.md"),
            "# Inbox\n- [ ] Demo klaarzetten [meeting:: Stand-up 2026-11-30] 📅 2026-11-30\n"
        );
    }

    #[test]
    fn a_meeting_word_alone_offers_every_meeting() {
        let mut prompt = ScriptedPrompt::non_interactive();
        prompt.interactive = true;

        let (directory, printed) = add_picking("Notities delen @meeting", &mut prompt);

        assert_eq!(prompt.shown_options.len(), 3);
        assert_eq!(read(&directory, "Inbox.md"), "# Inbox\n");
        assert_eq!(printed, "No meeting chosen, so nothing was added\n");
    }
}
