use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use kanban_core::hooks::{Agent, HookReport, HookState};

pub(crate) struct Choice {
    agent: Agent,
    state: HookState,
    path: PathBuf,
    checked: bool,
}

enum Input {
    Confirm,
    Cancel,
    Toggle(Vec<usize>),
}

fn selectable(state: HookState) -> bool {
    state != HookState::Invalid
}

pub(crate) fn offer(reports: impl IntoIterator<Item = HookReport>) -> Vec<Choice> {
    reports
        .into_iter()
        .filter(|report| report.state != HookState::NotFound)
        .map(|report| Choice {
            agent: report.agent,
            state: report.state,
            path: report.file_path,
            checked: selectable(report.state),
        })
        .collect()
}

fn parse(line: &str, rows: usize) -> Option<Input> {
    let line = line.trim();
    if line.is_empty() {
        return Some(Input::Confirm);
    }
    if line.eq_ignore_ascii_case("q") || line.chars().all(|c| c == '\u{1b}') {
        return Some(Input::Cancel);
    }
    line.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|token| !token.is_empty())
        .map(|token| {
            token
                .parse::<usize>()
                .ok()
                .filter(|row| (1..=rows).contains(row))
                .map(|row| row - 1)
        })
        .collect::<Option<_>>()
        .map(Input::Toggle)
}

pub(crate) fn pick(
    mut choices: Vec<Choice>,
    action: &str,
    mut input: impl BufRead,
    mut output: impl Write,
) -> io::Result<Vec<Agent>> {
    let name_width = choices
        .iter()
        .map(|choice| choice.agent.display_name().len())
        .max()
        .unwrap_or(0);
    let state_width = choices
        .iter()
        .map(|choice| choice.state.as_str().len())
        .max()
        .unwrap_or(0);
    let mut line = String::new();
    loop {
        for (row, choice) in choices.iter().enumerate() {
            writeln!(
                output,
                "{}) [{}] {:name_width$}  {:state_width$}  {}",
                row + 1,
                if choice.checked { 'x' } else { ' ' },
                choice.agent.display_name(),
                choice.state.as_str(),
                choice.path.display(),
            )?;
            if !selectable(choice.state) {
                writeln!(
                    output,
                    "       can't be selected: this config can't be read or parsed"
                )?;
            }
        }
        write!(output, "Toggle by number, Enter to {action}, q to cancel: ")?;
        output.flush()?;
        line.clear();
        // Ctrl-D ends a canonical-mode read without a newline, so only a full line confirms.
        if !line_completed(&mut input, &mut line)? {
            writeln!(output)?;
            return Ok(Vec::new());
        }
        match parse(&line, choices.len()) {
            Some(Input::Confirm) => {
                return Ok(choices
                    .iter()
                    .filter(|choice| choice.checked)
                    .map(|choice| choice.agent)
                    .collect())
            }
            Some(Input::Cancel) => return Ok(Vec::new()),
            Some(Input::Toggle(rows)) => {
                for row in rows {
                    let choice = &mut choices[row];
                    if selectable(choice.state) {
                        choice.checked = !choice.checked;
                    } else {
                        writeln!(output, "{} can't be selected.", choice.agent.display_name())?;
                    }
                }
            }
            None => writeln!(output, "Type row numbers such as 1 or 1 2.")?,
        }
    }
}

fn line_completed(input: &mut impl BufRead, line: &mut String) -> io::Result<bool> {
    input.read_line(line)?;
    Ok(line.ends_with('\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(agent: Agent, state: HookState) -> HookReport {
        HookReport {
            agent,
            file_path: PathBuf::from(format!("/home/{}/config.json", agent.as_str())),
            state,
            events_to_add: Vec::new(),
            events_to_fix: Vec::new(),
            kept_count: 0,
            backup_path: None,
            json_fragment: None,
            changed: false,
            error: None,
        }
    }

    fn both(claude: HookState, codex: HookState) -> Vec<Choice> {
        offer([report(Agent::Claude, claude), report(Agent::Codex, codex)])
    }

    fn run(choices: Vec<Choice>, input: &str) -> (Vec<Agent>, String) {
        let mut output = Vec::new();
        let picked = pick(choices, "install", input.as_bytes(), &mut output).unwrap();
        (picked, String::from_utf8(output).unwrap())
    }

    #[test]
    fn offers_only_agents_whose_config_directory_exists() {
        let offered = |claude, codex| {
            both(claude, codex)
                .into_iter()
                .map(|choice| choice.agent)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            offered(HookState::NotFound, HookState::Partial),
            [Agent::Codex]
        );
        assert_eq!(
            offered(HookState::Invalid, HookState::NotConnected),
            [Agent::Claude, Agent::Codex]
        );
        assert!(offered(HookState::NotFound, HookState::NotFound).is_empty());
    }

    #[test]
    fn enter_installs_every_offered_agent_except_an_invalid_one() {
        for state in [
            HookState::NotConnected,
            HookState::Partial,
            HookState::Connected,
        ] {
            let (picked, _) = run(both(state, state), "\n");
            assert_eq!(picked, [Agent::Claude, Agent::Codex]);
        }
        let (picked, _) = run(both(HookState::Invalid, HookState::Connected), "\n");
        assert_eq!(picked, [Agent::Codex]);
    }

    #[test]
    fn an_invalid_agent_cannot_be_toggled_on() {
        let (picked, output) = run(both(HookState::Connected, HookState::Invalid), "2\n\n");
        assert_eq!(picked, [Agent::Claude]);
        assert!(output.contains("2) [ ] Codex        invalid"));
        assert!(output.contains("can't be read or parsed"));
        assert!(output.contains("Codex can't be selected."));
    }

    #[test]
    fn toggled_rows_change_the_selection() {
        let choices = || both(HookState::NotConnected, HookState::Partial);
        assert_eq!(run(choices(), "1\n\n").0, [Agent::Codex]);
        assert_eq!(run(choices(), "1 2\n\n").0, Vec::<Agent>::new());
        assert_eq!(run(choices(), "1,2\n1\n\n").0, [Agent::Claude]);
        assert_eq!(run(choices(), "2\n2\n\n").0, [Agent::Claude, Agent::Codex]);
    }

    #[test]
    fn the_prompt_shows_each_row_with_its_state_and_path() {
        let (_, output) = run(both(HookState::Connected, HookState::NotConnected), "\n");
        assert_eq!(
            output,
            "1) [x] Claude Code  connected      /home/claude/config.json\n\
             2) [x] Codex        not_connected  /home/codex/config.json\n\
             Toggle by number, Enter to install, q to cancel: "
        );
    }

    #[test]
    fn cancel_and_end_of_input_select_nothing() {
        for input in ["q\n", "Q\n", "\u{1b}\n", "1\nq\n", "", "1\n", " ", "2\n "] {
            let (picked, _) = run(both(HookState::Partial, HookState::Partial), input);
            assert!(picked.is_empty(), "{input:?}");
        }
    }

    #[test]
    fn unknown_input_asks_again_without_changing_the_selection() {
        for input in ["3\n\n", "0\n\n", "x\n\n", "1 x\n\n", "\u{1b}[A\n\n"] {
            let (picked, output) = run(both(HookState::Partial, HookState::Partial), input);
            assert_eq!(picked, [Agent::Claude, Agent::Codex], "{input:?}");
            assert!(output.contains("Type row numbers"), "{input:?}");
        }
    }
}
