use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "vt",
    version,
    arg_required_else_help = true,
    about = "Todos in your Markdown notes, from the terminal",
    after_help = "Configuration (~/.config/vt/config.toml, every setting optional; ~/.config/vt/local.toml wins over it, for what stays on this machine):\n  vault = \"~/Documents/notes\"   where your notes are; the VAULT variable wins over this\n  inbox = \"Inbox.md\"           the note new todos go to\n  section = \"Todo\"             the '## ' section that projects collect todos in\n  agent_section = \"Agent\"      the '## ' section for an AI agent's own todos\n  ignore = [\"Templates\"]       folders, relative to the vault, that vt skips\n  week_ends_on = \"friday\"      the day @thisweek and @nextweek point to\n  month_ends_on = \"last\"       the day @thismonth, @nextmonth and @every-month point to\n  open_with = \"zed {file}:{line}\"  how vt open opens a note; Obsidian without it\n  archive_after_days = 30      how long a checked-off todo stays in its note (vt archive)\n  calendars = [{ name = \"work\", url = \"https://…/calendar.ics\" }]\n                               calendars that vt agenda and vt inbox --calendar read\n  calendar_days = 2            how many days of appointments vt agenda shows\n  calendar_cache_minutes = 60  how long vt reuses a downloaded calendar (vt sync refreshes now)\n  hook_instruction = \"...\"     what Claude Code does with the project note (vt hook)"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    #[command(
        about = "Show open todos, grouped per note",
        after_help = "Inside a repository that a project note lists under 'repos:', only that project's todos are shown.\n\nExamples:\n  vt todo            the current project, or everything outside a project\n  vt todo garden     notes whose path matches 'garden'\n  vt todo --all      everything"
    )]
    Todo {
        #[arg(help = "Only notes whose path matches this (typos allowed)")]
        project: Option<String>,

        #[arg(
            short,
            long,
            conflicts_with = "project",
            help = "Show the todos of every note"
        )]
        all: bool,

        #[arg(
            long,
            help = "Show the agent's own todos, from its section, instead of yours"
        )]
        agent: bool,
    },

    #[command(
        about = "Show every open todo with a due date, earliest first; --meetings for your calendars",
        after_help = "Examples:\n  vt agenda          your todos\n  vt agenda garden   the todos of notes matching 'garden'\n  vt agenda -m       the appointments in your calendars\n  vt agenda -mt      appointments and todos together"
    )]
    Agenda {
        #[arg(help = "Only todos of notes whose path matches this (typos allowed)")]
        project: Option<String>,
        #[arg(
            short,
            long,
            help = "Show the appointments in your calendars for the coming calendar_days"
        )]
        meetings: bool,
        #[arg(
            short,
            long,
            help = "Show your todos too; this is what vt agenda shows without --meetings"
        )]
        todos: bool,
    },

    #[command(
        about = "Show what you checked off in a period",
        after_help = "Periods: thisweek (default), lastweek, today, yesterday, thismonth, lastmonth, thisyear, lastyear (Dutch words work too)\n\nExamples:\n  vt recap\n  vt recap lastweek\n  vt recap thismonth --project garden"
    )]
    Recap {
        #[arg(default_value = "thisweek", help = "Which period to look back on")]
        period: String,

        #[arg(
            short,
            long,
            help = "Only notes whose path matches this (typos allowed)"
        )]
        project: Option<String>,
    },

    #[command(
        about = "Add a todo to your inbox, or show the inbox without text; --calendar picks from your calendars",
        after_help = "Examples:\n  vt inbox Call the plumber\n  vt inbox Call the plumber @tomorrow\n  vt inbox Rake the leaves +garden     (straight into a project)\n  vt inbox Review https://gitlab.com/acme/shop/-/merge_requests/12\n  vt inbox Prepare the slides @meeting-cpo  (for a meeting in your calendars)\n  vt inbox --calendar                  (pick from your calendars)\n\nDates: today, tomorrow, monday..sunday, thisweek, nextweek, thismonth, nextmonth, 25/11, 2026-12-01 (Dutch words work too)"
    )]
    Inbox {
        #[arg(
            long,
            conflicts_with = "words",
            help = "Pick appointments from your calendars for the coming week to add as todos"
        )]
        calendar: bool,
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            help = "The todo, with @date, +project and links"
        )]
        words: Vec<String>,
    },

    #[command(
        about = "Check off a todo; without a search term you pick from a list",
        after_help = "Examples:\n  vt tick milk\n  vt tick"
    )]
    Tick {
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            help = "Part of the todo text (typos allowed)"
        )]
        query: Vec<String>,
    },

    #[command(
        about = "Open the note of a todo in Obsidian, or in the editor set with open_with",
        after_help = "Obsidian opens the note at the heading the todo sits under; an editor at its line.\n\nExamples:\n  vt open beans\n  vt open          (pick a todo from a list)"
    )]
    Open {
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            help = "Part of the todo text (typos allowed)"
        )]
        query: Vec<String>,
    },

    #[command(
        about = "Set, change or clear the due date of a todo",
        after_help = "Examples:\n  vt due milk @friday\n  vt due plumber @none\n  vt due          (pick a todo, then type a date)"
    )]
    Due {
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            help = "Part of the todo text, optionally followed by @date or @none"
        )]
        words: Vec<String>,
    },

    #[command(
        name = "move",
        about = "Move a todo, with its details, into a project",
        after_help = "Examples:\n  vt move hose +garden\n  vt move hose        (pick the project from a list)\n  vt move             (pick the todo, then the project)"
    )]
    Move {
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            help = "Part of the todo text, optionally followed by +project"
        )]
        words: Vec<String>,
    },

    #[command(
        about = "Move checked-off todos, after archive_after_days, into an archive next to their note",
        after_help = "A todo checked off more than archive_after_days (30) ago moves, with its details, to '<note> archive.md' in the same folder, under the same headings. A checked-off todo without a ✅ date gets today's date first, so it moves later.\n\nExample:\n  vt archive"
    )]
    Archive,

    #[command(
        about = "Download your calendars again now, instead of waiting for calendar_cache_minutes",
        after_help = "vt keeps each calendar it downloaded for calendar_cache_minutes (60). vt sync refreshes them all at once and says which ones it could not reach.\n\nExample:\n  vt sync"
    )]
    Sync,

    #[command(
        about = "Print the project note for a Claude Code SessionStart hook",
        after_help = "Reads the hook event from stdin and prints the matching project note as JSON. Prints nothing outside a repository or without VAULT, so it never blocks a session.\n\nIn ~/.claude/settings.json:\n  \"SessionStart\": [{ \"hooks\": [{ \"type\": \"command\", \"command\": \"vt hook\" }] }]"
    )]
    Hook,
}
