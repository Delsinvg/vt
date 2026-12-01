use std::fmt;
use std::time::Duration;

use ureq::Agent;

const WAIT_AT_MOST: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq)]
pub struct DownloadError(pub String);

impl fmt::Display for DownloadError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

pub fn download(url: &str) -> Result<String, DownloadError> {
    let agent: Agent = Agent::config_builder()
        .timeout_global(Some(WAIT_AT_MOST))
        .build()
        .into();
    agent
        .get(url)
        .call()
        .and_then(|mut response| response.body_mut().read_to_string())
        .map_err(|error| DownloadError(explain(&error)))
}

fn explain(error: &ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(status) => format!("the server answered {status}"),
        ureq::Error::Timeout(_) => format!("no answer within {} seconds", WAIT_AT_MOST.as_secs()),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            "could not reach the server; are you offline?".to_string()
        }
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => "the url is not valid".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    fn answering(status: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut connection, _) = listener.accept().unwrap();
            let mut request = BufReader::new(connection.try_clone().unwrap());
            let mut line = String::new();
            while request.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
                line.clear();
            }
            write!(
                connection,
                "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
        });
        format!("http://{address}/calendar.ics")
    }

    #[test]
    fn says_what_the_server_answered_when_it_refuses() {
        assert_eq!(
            download(&answering("404 Not Found")),
            Err(DownloadError("the server answered 404".to_string()))
        );
    }

    #[test]
    fn does_not_repeat_a_url_it_cannot_use() {
        assert_eq!(
            download("http://calendar example.com/secret-token.ics"),
            Err(DownloadError("the url is not valid".to_string()))
        );
    }
}
