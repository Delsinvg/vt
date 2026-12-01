use std::io::{self, Write};

use crate::config::CalendarSource;

const NOT_EVERY_CALENDAR: &str = "not every calendar could be refreshed";

pub fn sync(
    sources: &[CalendarSource],
    refreshed: &[Result<(), String>],
    out: &mut impl Write,
) -> io::Result<()> {
    for (source, outcome) in sources.iter().zip(refreshed) {
        match outcome {
            Ok(()) => writeln!(out, "Refreshed calendar '{}'", source.name)?,
            Err(reason) => writeln!(
                out,
                "Could not refresh calendar '{}': {reason}",
                source.name
            )?,
        }
    }
    if refreshed.iter().any(Result::is_err) {
        return Err(io::Error::other(NOT_EVERY_CALENDAR));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calendars() -> Vec<CalendarSource> {
        ["werk", "thuis"]
            .into_iter()
            .map(|name| CalendarSource {
                name: name.to_string(),
                url: format!("https://example.com/{name}.ics"),
            })
            .collect()
    }

    #[test]
    fn says_which_calendars_it_refreshed() {
        let mut out = Vec::new();

        sync(&calendars(), &[Ok(()), Ok(())], &mut out).unwrap();

        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Refreshed calendar 'werk'\nRefreshed calendar 'thuis'\n"
        );
    }

    #[test]
    fn fails_when_one_calendar_could_not_be_refreshed() {
        let mut out = Vec::new();

        let error = sync(
            &calendars(),
            &[Err("no answer within 5 seconds".to_string()), Ok(())],
            &mut out,
        )
        .unwrap_err();

        assert_eq!(
            String::from_utf8(out).unwrap(),
            "Could not refresh calendar 'werk': no answer within 5 seconds\n\
             Refreshed calendar 'thuis'\n"
        );
        assert_eq!(error.to_string(), "not every calendar could be refreshed");
    }
}
