//! Turns PuTTY-style arguments into a launch plan: plink running inside a terminal tab,
//! or dusktty connecting by itself.
//!
//! plink accepts the same command line as PuTTY (`-l`, `-P`, `-pw`, `-i`, `-load`, ...),
//! so the arguments are passed through unchanged. Only the protocol is made explicit.
//! dusktty takes PuTTY's SSH login options only, so those are checked before it starts.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::config::{Config, Terminal};

/// Flags that already choose a protocol (or a saved session that carries one).
const PROTOCOL_FLAGS: &[&str] = &["-ssh", "-ssh-connection", "-telnet", "-rlogin", "-raw", "-serial", "-load"];

/// plink flag that skips the "Access granted. Press Return to begin session." prompt.
const NO_ACCESS_PROMPT: &str = "-no-antispoof";

/// PuTTY options dusktty reads, each followed by a value.
const DUSKTTY_VALUE_FLAGS: &[&str] = &["-l", "-pw", "-P"];

/// PuTTY/plink options dusktty accepts and ignores (its `args::IGNORED`).
const DUSKTTY_IGNORED_FLAGS: &[&str] =
    &["-ssh", "-2", "-4", "-6", "-v", "-batch", "-no-antispoof", "-t", "-agent", "-noagent", "-a", "-A", "-x", "-X", "-C"];

/// PuTTY options dusktty doesn't take, named in the refusal. Any other word that looks like
/// an option is named by position only (see `check_dusktty_args`).
const PUTTY_ONLY_FLAGS: &[(&str, &str)] = &[
    ("-load", "저장된 세션"),
    ("-i", "키 파일"),
    ("-L", "포트 전달"),
    ("-R", "포트 전달"),
    ("-D", "포트 전달"),
    ("-m", "원격 명령 파일"),
    ("-telnet", "telnet 접속"),
    ("-rlogin", "rlogin 접속"),
    ("-raw", "raw 접속"),
    ("-serial", "시리얼 접속"),
];

/// How long to wait for `wezterm cli spawn` before giving up on the running window.
const SPAWN_TIMEOUT: Duration = Duration::from_secs(10);

pub fn plink_args(putty_args: &[String]) -> Vec<String> {
    let mut args = putty_args.to_vec();
    // PuTTY takes `@session` as shorthand for `-load session`; plink does not.
    if let Some(session) = args.first().and_then(|a| a.strip_prefix('@')).filter(|s| !s.is_empty()) {
        let session = session.to_string();
        args.splice(0..1, ["-load".to_string(), session]);
    }
    if !args.iter().any(|a| PROTOCOL_FLAGS.contains(&a.as_str())) {
        args.insert(0, "-ssh".to_string());
    }
    args
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Wait for the step and fall through to the next one if it exits non-zero.
    /// Steps that are not waited for count as done once they start.
    pub wait: bool,
}

pub fn plan(cfg: &Config, putty_args: &[String]) -> Result<Vec<Step>, String> {
    if cfg.terminal == Terminal::Dusktty {
        return dusktty_plan(cfg, putty_args);
    }
    let command = plink_command(
        cfg,
        putty_args,
        "plink를 찾지 못했습니다.\nPuTTY를 설치하거나 termhop.conf에 `plink = <경로>`를 적어 주세요.",
    )?;

    Ok(match cfg.terminal {
        Terminal::WezTerm => {
            let wezterm = require(
                cfg.wezterm.as_deref(),
                "wezterm",
                &[r"C:\Program Files\WezTerm\wezterm.exe"],
                "WezTerm을 찾지 못했습니다.\nWezTerm을 설치하거나 termhop.conf에 `wezterm = <경로>` 또는 `terminal = wt`를 적어 주세요.",
            )?;
            let (cli, gui) = wezterm_pair(&wezterm);
            vec![
                // Add a tab to the running WezTerm window. `--no-auto-start` keeps it from
                // starting a hidden mux server (and reporting success) when no window is open.
                Step { program: cli, args: with_prefix(&["cli", "--no-auto-start", "spawn", "--"], &command), wait: true },
                // Otherwise open a new window.
                Step { program: gui, args: with_prefix(&["start", "--"], &command), wait: false },
            ]
        }
        Terminal::Dusktty => unreachable!("handled above"),
        Terminal::WindowsTerminal => {
            let wt = match cfg.wt.as_deref() {
                Some(p) => check_explicit(p, "wt")?,
                // Not checked: wt.exe is an app execution alias that file checks can't see.
                None => find_in_path("wt").unwrap_or_else(|| PathBuf::from("wt")),
            };
            let command: Vec<String> = command.iter().map(|a| wt_encode(a)).collect();
            // `-w 0` targets the most recent window, so the session opens as a new tab.
            vec![Step { program: wt, args: with_prefix(&["-w", "0", "new-tab", "--"], &command), wait: false }]
        }
    })
}

/// plink and its arguments, for a terminal to run.
fn plink_command(cfg: &Config, putty_args: &[String], not_found: &str) -> Result<Vec<String>, String> {
    let plink_args = plink_args(putty_args);
    // Checked up front: a missing program would otherwise only flash an error inside a tab.
    let plink = require(cfg.plink.as_deref(), "plink", &[r"C:\Program Files\PuTTY\plink.exe"], not_found)?;
    let mut command = vec![plink.to_string_lossy().into_owned()];
    // A PuTTY window goes straight into the session after an automatic login; plink
    // instead waits for Return at "Access granted" unless told not to.
    if !cfg.access_prompt && !plink_args.iter().any(|a| a == NO_ACCESS_PROMPT) {
        command.push(NO_ACCESS_PROMPT.to_string());
    }
    command.extend(plink_args);
    Ok(command)
}

/// dusktty opens its own window each time; it has no way to add a tab to one that is
/// already open. It logs in with its built-in SSH, or with `dusktty_ssh = plink` runs
/// plink in its pane (`-e`, which starts the program directly, not through cmd).
fn dusktty_plan(cfg: &Config, putty_args: &[String]) -> Result<Vec<Step>, String> {
    let args = if cfg.dusktty_plink {
        let not_found = "termhop.conf에 `dusktty_ssh = plink`가 있어 plink가 필요한데 찾지 못했습니다.\n\
                         PuTTY를 설치하거나 `plink = <경로>`를 적어 주세요. \
                         그 줄을 지우면 dusktty 내장 SSH로 접속합니다.";
        with_prefix(&["-e"], &plink_command(cfg, putty_args, not_found)?)
    } else {
        check_dusktty_args(putty_args)?;
        putty_args.to_vec()
    };
    let dusktty = match cfg.dusktty.as_deref() {
        Some(p) => check_explicit(p, "dusktty")?,
        // dusktty ships as a zip with no installer, so also look next to termhop.
        None => find_in_path("dusktty").or_else(beside_termhop).ok_or_else(|| {
            "dusktty를 찾지 못했습니다.\n\
             https://github.com/hyunhonoh/dusktty/releases 에서 받은 dusktty.exe를 termhop.exe와 같은 폴더에 두거나, \
             termhop.conf에 `dusktty = <경로>`를 적어 주세요."
                .to_string()
        })?,
    };
    Ok(vec![Step { program: dusktty, args, wait: false }])
}

/// dusktty opens a plain local shell, with a notice, when it can't read the address; from a
/// launcher's connect button that looks like a connection that went nowhere. Refuse here
/// instead. Unknown words are named by position only: a password with a space in it that
/// the launcher didn't quote leaves pieces that can look like options.
fn check_dusktty_args(args: &[String]) -> Result<(), String> {
    let use_plink = |position: usize, what: &str| {
        Err(format!(
            "dusktty로는 열 수 없는 접속입니다 ({position}번째 인자: {what}).\n\
             dusktty는 -l, -pw, -P, [사용자@]호스트만 받습니다.\n\
             이런 접속은 termhop.conf에 `dusktty_ssh = plink`를 적으면 dusktty 안에서 plink가 처리합니다(PuTTY 설치 필요)."
        ))
    };
    let no_host = || Err("접속할 서버 주소가 없습니다.\n런처에 서버 주소가 설정돼 있는지 확인해 주세요.".to_string());
    // The one positional argument, and whether it names a server (`""` and `user@` don't).
    let mut host: Option<bool> = None;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let position = i + 1;
        if DUSKTTY_VALUE_FLAGS.contains(&arg) {
            i += 1;
            let Some(value) = args.get(i) else {
                // dusktty would reject it; a launcher template with an empty value at the end.
                return Err(format!("{arg} 뒤에 값이 없습니다 ({position}번째 인자).\n런처의 접속 설정을 확인해 주세요."));
            };
            if arg == "-P" && !value.parse::<u16>().is_ok_and(|p| p != 0) {
                return Err(format!(
                    "-P 다음 값({}번째 인자)이 포트 번호(1~65535)가 아닙니다.\n런처의 포트 설정을 확인해 주세요.",
                    i + 1
                ));
            }
        } else if DUSKTTY_IGNORED_FLAGS.contains(&arg) {
        } else if arg.starts_with('@') {
            return use_plink(position, "저장된 세션");
        } else if let Some((flag, what)) = PUTTY_ONLY_FLAGS.iter().find(|(f, _)| *f == arg) {
            return use_plink(position, &format!("{flag}, {what}"));
        } else if arg.starts_with('-') {
            return use_plink(position, "지원하지 않는 옵션");
        } else if host.is_some() {
            return Err(format!(
                "서버 주소 뒤에 인자가 더 있습니다 ({position}번째).\n\
                 비밀번호에 공백이 있으면 런처가 따옴표 없이 넘겼을 수 있습니다.\n\
                 원격 명령까지 넘기는 런처라면 termhop.conf에 `dusktty_ssh = plink`를 적어 주세요(PuTTY 설치 필요)."
            ));
        } else {
            host = Some(!arg.is_empty() && !arg.rsplit_once('@').is_some_and(|(_, h)| h.is_empty()));
        }
        i += 1;
    }
    if host != Some(true) {
        return no_host();
    }
    Ok(())
}

fn beside_termhop() -> Option<PathBuf> {
    let file = if cfg!(windows) { "dusktty.exe" } else { "dusktty" };
    Some(env::current_exe().ok()?.parent()?.join(file)).filter(|p| p.is_file())
}

/// Windows Terminal re-joins the arguments after `--` into one command line, adding quotes
/// only around arguments with a space and escaping nothing, and it splits on a bare `;`.
/// Pre-encode each argument so that the program behind it parses back the original.
fn wt_encode(arg: &str) -> String {
    let wt_quotes = arg.contains(' ');
    let self_quote = !wt_quotes && (arg.is_empty() || arg.contains('\t'));
    let mut out = String::with_capacity(arg.len() + 2);
    let mut backslashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => {
                backslashes += 1;
                continue;
            }
            '"' => out.push_str(&"\\".repeat(backslashes * 2 + 1)),
            _ => out.push_str(&"\\".repeat(backslashes)),
        }
        backslashes = 0;
        out.push(c);
    }
    // Backslashes right before a closing quote must be doubled to stay literal.
    let closing_quote = wt_quotes || self_quote;
    out.push_str(&"\\".repeat(if closing_quote { backslashes * 2 } else { backslashes }));
    if self_quote {
        out = format!("\"{out}\"");
    }
    out.replace(';', r"\;")
}

pub fn run(steps: &[Step]) -> Result<(), String> {
    let mut errors = Vec::new();
    for step in steps {
        let mut cmd = Command::new(&step.program);
        cmd.args(&step.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        hide_console(&mut cmd);
        let outcome = match cmd.spawn() {
            Err(e) => Err(e.to_string()),
            Ok(_) if !step.wait => Ok(()),
            Ok(mut child) => wait_with_timeout(&mut child, SPAWN_TIMEOUT),
        };
        match outcome {
            Ok(()) => return Ok(()),
            Err(e) => errors.push(format!("{}: {e}", step.program.display())),
        }
    }
    Err(errors.join("\n"))
}

fn wait_with_timeout(child: &mut std::process::Child, timeout: Duration) -> Result<(), String> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("종료 코드 {status}")),
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("응답 없음".to_string());
            }
            Ok(None) => thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// One line per step for display, with `-pw` values hidden and spaced arguments quoted.
pub fn describe(steps: &[Step]) -> String {
    steps
        .iter()
        .map(|step| {
            let mut parts = vec![quote_for_display(&step.program.to_string_lossy())];
            parts.extend(masked(&step.args).iter().map(|a| quote_for_display(a)));
            parts.join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn quote_for_display(s: &str) -> String {
    if s.is_empty() || s.contains(char::is_whitespace) {
        format!("\"{s}\"")
    } else {
        s.to_string()
    }
}

/// Copy of `args` with the value after `-pw` replaced.
pub fn masked(args: &[String]) -> Vec<String> {
    let mut out = args.to_vec();
    for i in 1..out.len() {
        if args[i - 1] == "-pw" {
            out[i] = "****".to_string();
        }
    }
    out
}

fn with_prefix(prefix: &[&str], rest: &[String]) -> Vec<String> {
    prefix.iter().map(|s| s.to_string()).chain(rest.iter().cloned()).collect()
}

/// Explicit path (must exist), else PATH, else the first install location that exists.
fn require(explicit: Option<&Path>, name: &str, install_paths: &[&str], not_found: &str) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        return check_explicit(p, name);
    }
    find_in_path(name)
        .or_else(|| {
            if cfg!(windows) {
                install_paths.iter().map(PathBuf::from).find(|p| p.is_file())
            } else {
                None
            }
        })
        .ok_or_else(|| not_found.to_string())
}

fn check_explicit(path: &Path, name: &str) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err(format!("termhop.conf의 `{name}` 값이 비어 있습니다."));
    }
    if path.symlink_metadata().is_ok() {
        Ok(path.to_path_buf())
    } else {
        Err(format!("termhop.conf에 적은 {name} 경로가 없습니다:\n{}", path.display()))
    }
}

fn find_in_path(name: &str) -> Option<PathBuf> {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    // symlink_metadata also sees app execution aliases such as wt.exe.
    env::split_paths(&env::var_os("PATH")?).map(|dir| dir.join(&file)).find(|p| p.symlink_metadata().is_ok())
}

/// `(cli, gui)` programs for WezTerm. On Windows `wezterm.exe` is a console program that
/// has the `cli` subcommand, and `wezterm-gui.exe` opens a window without a console
/// flashing up. Either one may be what the settings point at.
fn wezterm_pair(configured: &Path) -> (PathBuf, PathBuf) {
    if !cfg!(windows) {
        return (configured.to_path_buf(), configured.to_path_buf());
    }
    let dir = configured.parent().unwrap_or(Path::new(""));
    let sibling = |file: &str| Some(dir.join(file)).filter(|p| p.is_file());
    let is_gui = configured
        .file_name()
        .is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case("wezterm-gui.exe"));
    if is_gui {
        (sibling("wezterm.exe").unwrap_or_else(|| configured.to_path_buf()), configured.to_path_buf())
    } else {
        (configured.to_path_buf(), sibling("wezterm-gui.exe").unwrap_or_else(|| configured.to_path_buf()))
    }
}

#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_cmd: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    /// A file that exists, to stand in for plink/wezterm/wt in plans.
    fn existing() -> PathBuf {
        env::current_exe().unwrap()
    }

    #[test]
    fn adds_ssh_when_no_protocol_given() {
        let args = s(&["-pw", "secret", "-l", "user", "-P", "2222", "example.com"]);
        assert_eq!(plink_args(&args), s(&["-ssh", "-pw", "secret", "-l", "user", "-P", "2222", "example.com"]));
    }

    #[test]
    fn keeps_existing_protocol_or_session() {
        let ssh = s(&["-ssh", "user@example.com"]);
        assert_eq!(plink_args(&ssh), ssh);
        let session = s(&["-load", "work"]);
        assert_eq!(plink_args(&session), session);
    }

    #[test]
    fn rewrites_at_session_shorthand() {
        assert_eq!(plink_args(&s(&["@work"])), s(&["-load", "work"]));
        assert_eq!(plink_args(&s(&["@"])), s(&["-ssh", "@"]));
    }

    #[test]
    fn masks_only_password_values() {
        let args = s(&["-ssh", "-pw", "secret", "-l", "user", "host"]);
        assert_eq!(masked(&args), s(&["-ssh", "-pw", "****", "-l", "user", "host"]));
        assert_eq!(masked(&s(&["-pw"])), s(&["-pw"]));
    }

    #[test]
    fn describe_hides_password_and_quotes_spaces() {
        let steps = vec![Step { program: "C:\\Program Files\\x.exe".into(), args: s(&["-pw", "a b", "h"]), wait: false }];
        assert_eq!(describe(&steps), "\"C:\\Program Files\\x.exe\" -pw **** h");
    }

    #[test]
    fn wezterm_plan_spawns_tab_then_falls_back_to_window() {
        let exe = existing();
        let cfg = Config { plink: Some(exe.clone()), wezterm: Some(exe.clone()), ..Config::default() };
        let steps = plan(&cfg, &s(&["-ssh", "host"])).unwrap();
        let p = exe.to_string_lossy().into_owned();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].args, s(&["cli", "--no-auto-start", "spawn", "--", &p, "-no-antispoof", "-ssh", "host"]));
        assert!(steps[0].wait);
        assert_eq!(steps[1].args, s(&["start", "--", &p, "-no-antispoof", "-ssh", "host"]));
        assert!(!steps[1].wait);
    }

    #[test]
    fn access_prompt_flag_follows_settings() {
        let exe = existing();
        let base = Config { plink: Some(exe.clone()), wezterm: Some(exe.clone()), ..Config::default() };
        let count = |cfg: &Config, args: &[&str]| {
            plan(cfg, &s(args)).unwrap()[0].args.iter().filter(|a| *a == "-no-antispoof").count()
        };
        assert_eq!(count(&base, &["host"]), 1);
        assert_eq!(count(&base, &["-no-antispoof", "host"]), 1);
        assert_eq!(count(&Config { access_prompt: true, ..base.clone() }, &["host"]), 0);
    }

    #[test]
    fn explicit_paths_must_exist() {
        let cfg = Config { plink: Some("/no/such/plink".into()), ..Config::default() };
        assert!(plan(&cfg, &s(&["host"])).unwrap_err().contains("/no/such/plink"));
        let cfg = Config { plink: Some("".into()), ..Config::default() };
        assert!(plan(&cfg, &s(&["host"])).is_err());
    }

    #[test]
    fn dusktty_plan_passes_putty_arguments_unchanged() {
        let exe = existing();
        let cfg = Config { terminal: Terminal::Dusktty, dusktty: Some(exe.clone()), ..Config::default() };
        let args = s(&["-ssh", "-l", "user", "-pw", "-e --x=1", "-P", "2222", "example.com"]);
        let steps = plan(&cfg, &args).unwrap();
        assert_eq!(steps, vec![Step { program: exe, args, wait: false }]);
    }

    #[test]
    fn dusktty_plan_needs_no_plink() {
        let exe = existing();
        let cfg = Config {
            terminal: Terminal::Dusktty,
            dusktty: Some(exe.clone()),
            plink: Some("/no/such/plink".into()),
            ..Config::default()
        };
        assert!(plan(&cfg, &s(&["user@host"])).is_ok());
    }

    #[test]
    fn dusktty_refuses_what_it_cannot_open() {
        let cfg = Config { terminal: Terminal::Dusktty, dusktty: Some(existing()), ..Config::default() };
        let err = |args: &[&str]| plan(&cfg, &s(args)).unwrap_err();
        assert!(err(&["@work"]).contains("1번째 인자: 저장된 세션"));
        assert!(err(&["-load", "work"]).contains("1번째 인자: -load"));
        assert!(err(&["-l", "u", "-i", "key.ppk", "host"]).contains("3번째 인자: -i, 키 파일"));
        assert!(err(&["-telnet", "host"]).contains("1번째"));
        assert!(err(&["-l", "u", "host", "extra"]).contains("4번째"));
        // A value flag with nothing after it, as an empty template variable at the end leaves.
        assert!(err(&["host", "-pw"]).contains("-pw 뒤에 값이 없습니다"));
        assert!(err(&["-l", "u", "host", "-P"]).contains("4번째"));
        assert!(err(&[""]).contains("서버 주소"));
        assert!(err(&["-l", "u", ""]).contains("서버 주소"));
        // An unquoted password piece is reported by position, never shown.
        assert!(!err(&["-pw", "a", "-secret", "host"]).contains("secret"));
        assert!(err(&["user@"]).contains("서버 주소"));
        assert!(err(&["user@", "host"]).contains("2번째"));
        assert!(err(&["-P", "0", "host"]).contains("2번째"));
        assert!(err(&["-P", "ssh", "host"]).contains("2번째"));
        assert!(plan(&cfg, &s(&["-P", "65535", "host"])).is_ok());
        assert!(err(&["-l", "u"]).contains("서버 주소"));
        assert!(err(&["-pw"]).contains("-pw 뒤에 값이 없습니다"));
    }

    #[test]
    fn dusktty_can_run_plink_in_its_pane() {
        let exe = existing();
        let p = exe.to_string_lossy().into_owned();
        let cfg = Config {
            terminal: Terminal::Dusktty,
            dusktty_plink: true,
            dusktty: Some(exe.clone()),
            plink: Some(exe.clone()),
            ..Config::default()
        };
        // What the built-in SSH can't take goes to plink as it would in WezTerm.
        let steps = plan(&cfg, &s(&["@work"])).unwrap();
        assert_eq!(steps, vec![Step { program: exe, args: s(&["-e", &p, "-no-antispoof", "-load", "work"]), wait: false }]);
        let steps = plan(&cfg, &s(&["-i", "k.ppk", "-pw", "a b&c", "host"])).unwrap();
        assert_eq!(steps[0].args, s(&["-e", &p, "-no-antispoof", "-ssh", "-i", "k.ppk", "-pw", "a b&c", "host"]));
        let cfg = Config { plink: Some("/no/such/plink".into()), ..cfg };
        assert!(plan(&cfg, &s(&["host"])).unwrap_err().contains("/no/such/plink"));
    }

    #[test]
    fn dusktty_explicit_path_must_exist() {
        let cfg = Config { terminal: Terminal::Dusktty, dusktty: Some("/no/such/dusktty".into()), ..Config::default() };
        assert!(plan(&cfg, &s(&["host"])).unwrap_err().contains("/no/such/dusktty"));
    }

    /// Windows Terminal's handling of the arguments after `--`: unescape `\;`, then join
    /// with spaces, quoting only arguments that contain a space.
    fn wt_rebuild(args: &[String]) -> String {
        args.iter()
            .map(|a| a.replace(r"\;", ";"))
            .map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Splits a command line the way the MSVC runtime (and PuTTY) do.
    fn msvc_split(line: &str) -> Vec<String> {
        let chars: Vec<char> = line.chars().collect();
        let (mut args, mut cur, mut in_arg, mut quoted, mut i) = (Vec::new(), String::new(), false, false, 0);
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' {
                let start = i;
                while i < chars.len() && chars[i] == '\\' {
                    i += 1;
                }
                let n = i - start;
                if i < chars.len() && chars[i] == '"' {
                    cur.push_str(&"\\".repeat(n / 2));
                    if n % 2 == 1 {
                        cur.push('"');
                        i += 1;
                    }
                } else {
                    cur.push_str(&"\\".repeat(n));
                }
                in_arg = true;
                continue;
            }
            if c == '"' {
                quoted = !quoted;
                in_arg = true;
            } else if (c == ' ' || c == '\t') && !quoted {
                if in_arg {
                    args.push(std::mem::take(&mut cur));
                    in_arg = false;
                }
            } else {
                cur.push(c);
                in_arg = true;
            }
            i += 1;
        }
        if in_arg {
            args.push(cur);
        }
        args
    }

    #[test]
    fn wt_encoding_round_trips_awkward_arguments() {
        let originals = s(&[
            "plain", "", "a b", "pa\"ss", "a;b", "a\\;b", ";", "end;", "ab c\\", "tab\there", "\\\\server\\x",
            "q\\\"x", "sp \"q\" \\", "%PATH% ^&|",
        ]);
        let encoded: Vec<String> = originals.iter().map(|a| wt_encode(a)).collect();
        assert_eq!(msvc_split(&wt_rebuild(&encoded)), originals);
    }

    #[test]
    fn windows_terminal_plan_encodes_arguments() {
        let exe = existing();
        let cfg = Config { terminal: Terminal::WindowsTerminal, plink: Some(exe.clone()), wt: Some(exe.clone()), ..Config::default() };
        let steps = plan(&cfg, &s(&["-ssh", "-pw", "a;b", "host"])).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].args[..4], s(&["-w", "0", "new-tab", "--"]));
        assert_eq!(steps[0].args[5..], s(&["-no-antispoof", "-ssh", "-pw", r"a\;b", "host"]));
    }

    #[cfg(unix)]
    #[test]
    fn run_falls_through_failed_waited_step() {
        let steps = vec![
            Step { program: "false".into(), args: vec![], wait: true },
            Step { program: "true".into(), args: vec![], wait: false },
        ];
        assert!(run(&steps).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn waited_step_times_out() {
        let mut child = Command::new("sleep").arg("5").spawn().unwrap();
        assert!(wait_with_timeout(&mut child, Duration::from_millis(100)).is_err());
    }

    #[test]
    fn run_reports_every_failure() {
        let steps = vec![
            Step { program: "termhop-missing-a".into(), args: vec![], wait: true },
            Step { program: "termhop-missing-b".into(), args: vec![], wait: false },
        ];
        let err = run(&steps).unwrap_err();
        assert!(err.contains("termhop-missing-a") && err.contains("termhop-missing-b"));
    }
}
