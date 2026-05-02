use anyhow::{Result, anyhow};
use rustyline::{error::ReadlineError, Editor as RlEditor};
use rustyline::history::DefaultHistory;
use rustyline::completion::{Completer, Pair, FilenameCompleter};
use rustyline::hint::Hinter;
use rustyline::highlight::Highlighter;
use rustyline::validate::Validator;
use rustyline::Helper;
use rustyline::Context as RlContext;
use serde::{Deserialize, Serialize};
use crossterm::style::{Stylize, Color};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Deserialize, Serialize, Debug, Default)]
struct Theme {
    user: Option<String>,
    cwd: Option<String>,
    prompt: Option<String>,
}

#[derive(Deserialize, Serialize, Debug, Default)]
struct Config {
    prompt: Option<String>,
    aliases: Option<HashMap<String, String>>,
    theme: Option<Theme>,
}

// Example default config and plugins embedded so `init` can write them.
const EXAMPLE_CONFIG: &str = r#"# Example prompt supports placeholders: {cwd} and {user}
prompt = "{user}@{cwd}> "

[aliases]
ll = "ls -la"
gs = "git status"

[theme]
user = "green"
cwd = "cyan"
"#;

const EXAMPLE_ECHO_SH: &str = r#"#!/usr/bin/env sh
# Simple echo plugin
printf "%s\n" "$*"
"#;

const EXAMPLE_ECHO_BAT: &str = r#"@echo off
REM Simple echo plugin for Windows
echo %*
"#;

fn get_home_dir() -> Option<PathBuf> {
    if let Ok(h) = env::var("DRIVESHELL_HOME") {
        return Some(PathBuf::from(h));
    }
    dirs::home_dir()
}

fn load_config() -> Config {
    let mut cfg = Config::default();
    if let Some(mut path) = get_home_dir() {
        path.push(".driveshellrc");
        if path.exists() {
            if let Ok(text) = fs::read_to_string(&path) {
                if let Ok(parsed) = toml::from_str::<Config>(&text) {
                    cfg = parsed;
                }
            }
        }
    }
    cfg
}

fn save_config(cfg: &Config) -> Result<()> {
    let mut path = get_home_dir().ok_or_else(|| anyhow!("Could not find home directory"))?;
    path.push(".driveshellrc");
    let toml_str = toml::to_string_pretty(cfg)?;
    fs::write(&path, toml_str)?;
    Ok(())
}

// Load plugin executables from ~/.driveshell/plugins
fn load_plugins() -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    if let Some(mut dir) = get_home_dir() {
        dir.push(".driveshell");
        dir.push("plugins");
        if dir.exists() && dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    if let Ok(ft) = entry.file_type() {
                        if ft.is_file() || ft.is_symlink() {
                            if let Some(stem) = entry.path().file_stem().and_then(|s| s.to_str()) {
                                map.insert(stem.to_ascii_lowercase(), entry.path());
                            }
                        }
                    }
                }
            }
        }
    }
    map
}

// Simple shell helper that provides completions for builtins, aliases and filenames
struct ShellHelper {
    file_comp: FilenameCompleter,
    commands: Vec<String>,
    path_cache: Vec<String>,
}

impl ShellHelper {
    fn new(commands: Vec<String>) -> Self {
        // build a cache of executables from PATH for faster completion
        let mut path_cache: Vec<String> = Vec::new();
        if let Ok(pathvar) = env::var("PATH") {
            for d in env::split_paths(&pathvar) {
                if let Ok(rd) = fs::read_dir(&d) {
                    for e in rd.flatten() {
                        let p = e.path();
                        if is_executable_path(&p) {
                            if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                                path_cache.push(n.to_string());
                            }
                        }
                    }
                }
            }
        }
        path_cache.sort();
        path_cache.dedup();
        Self { file_comp: FilenameCompleter::new(), commands, path_cache }
    }

    fn refresh(&mut self, cfg: &Config, plugins: &HashMap<String, PathBuf>) {
        // rebuild command list: builtins + aliases + plugins
        self.commands.clear();
        let base = vec![
            "cd", "init", "exit", "quit", "alias", "unalias", "prompt", "reload", "source", "help", "refresh",
        ];
        for b in base { self.commands.push(b.to_string()); }
        if let Some(ref aliases) = cfg.aliases {
            for k in aliases.keys() { self.commands.push(k.clone()); }
        }
        for k in plugins.keys() { self.commands.push(k.clone()); }

        // rebuild PATH cache
        self.path_cache.clear();
        if let Ok(pathvar) = env::var("PATH") {
            for d in env::split_paths(&pathvar) {
                if let Ok(rd) = fs::read_dir(&d) {
                    for e in rd.flatten() {
                        let p = e.path();
                        if is_executable_path(&p) {
                            if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                                self.path_cache.push(n.to_string());
                            }
                        }
                    }
                }
            }
        }
        self.path_cache.sort();
        self.path_cache.dedup();
    }
}

impl Completer for ShellHelper {
    type Candidate = Pair;

    fn complete(&self, line: &str, pos: usize, ctx: &RlContext<'_>) -> rustyline::Result<(usize, Vec<Pair>)> {
        // find token start
        let start = match line[..pos].rfind(|c: char| c.is_whitespace()) { Some(i) => i + 1, None => 0 };
        // if first token, propose commands and PATH entries; otherwise delegate to filename completer
        if start == 0 {
            let token = &line[start..pos];
            
            let mut res: Vec<Pair> = Vec::new();
            for cmd in &self.commands {
                if token.is_empty() || cmd.starts_with(token) || fuzzy_match(cmd, token) {
                    res.push(Pair { display: cmd.clone(), replacement: cmd.clone() });
                }
            }
            // also include filename completions if token contains a path separator
            if token.contains(std::path::MAIN_SEPARATOR) {
                let (s, mut p) = self.file_comp.complete(line, pos, ctx)?;
                res.append(&mut p);
                return Ok((s, res));
            }
            // use cached PATH entries for matches
            for n in &self.path_cache {
                if token.is_empty() || n.starts_with(token) || fuzzy_match(n, token) {
                    res.push(Pair { display: n.clone(), replacement: n.clone() });
                }
            }
            // dedupe and sort
            res.sort_by(|a, b| a.display.cmp(&b.display));
            res.dedup_by(|a, b| a.display == b.display && a.replacement == b.replacement);
            return Ok((start, res));
        }
        self.file_comp.complete(line, pos, ctx)
    }
}

impl Hinter for ShellHelper { type Hint = String; }
impl Highlighter for ShellHelper {}
impl Validator for ShellHelper {}
impl Helper for ShellHelper {}

fn is_executable_path(p: &std::path::Path) -> bool {
    if !p.exists() { return false; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(p) {
            return meta.permissions().mode() & 0o111 != 0;
        }
        return false;
    }
    #[cfg(windows)]
    {
        if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if let Ok(pathext) = env::var("PATHEXT") {
                for part in pathext.split(';') {
                    let part = part.trim_start_matches('.');
                    if part.eq_ignore_ascii_case(ext) {
                        return true;
                    }
                }
            }
        }
        false
    }
    #[cfg(not(any(unix, windows)))]
    {
        // conservative default
        true
    }
}

// simple fuzzy subsequence matcher (case-insensitive)
fn fuzzy_match(s: &str, pat: &str) -> bool {
    if pat.is_empty() { return true; }
    let mut s_iter = s.chars();
    for pc in pat.chars() {
        let mut found = false;
        while let Some(sc) = s_iter.next() {
            if sc.eq_ignore_ascii_case(&pc) { found = true; break; }
        }
        if !found { return false; }
    }
    true
}

fn format_prompt(cfg: &Config) -> String {
    // simple color name -> Color mapper; defaults to Reset
    fn parse_color(name: &str) -> Color {
        match name.to_ascii_lowercase().as_str() {
            "black" => Color::AnsiValue(0),
            "red" => Color::AnsiValue(1),
            "green" => Color::AnsiValue(2),
            "yellow" => Color::AnsiValue(3),
            "blue" => Color::AnsiValue(4),
            "magenta" => Color::AnsiValue(5),
            "cyan" => Color::AnsiValue(6),
            "white" => Color::AnsiValue(7),
            _ => Color::Reset,
        }
    }

    let raw = cfg.prompt.as_ref().map(String::as_str).unwrap_or("driveshell> ");
    let cwd_raw = env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| ".".to_string());
    let user_raw = env::var("USER").or_else(|_| env::var("USERNAME")).unwrap_or_else(|_| "user".to_string());

    // apply theme colors if present
    let styled_user = if let Some(theme) = &cfg.theme {
        if let Some(ref c) = theme.user {
            format!("{}", user_raw.with(parse_color(c)))
        } else { user_raw.clone() }
    } else { user_raw.clone() };

    let styled_cwd = if let Some(theme) = &cfg.theme {
        if let Some(ref c) = theme.cwd {
            format!("{}", cwd_raw.with(parse_color(c)))
        } else { cwd_raw.clone() }
    } else { cwd_raw.clone() };

    raw.replace("{cwd}", &styled_cwd).replace("{user}", &styled_user)
}

fn run_command_line(line: &str, cfg: &mut Config) -> Result<()> {
    let mut line = line.trim().to_string();
    if line.is_empty() {
        return Ok(());
    }

    let mut parts_iter = line.split_whitespace();
    let cmd = parts_iter.next().unwrap();
    let cmd_l = cmd.to_ascii_lowercase();
    let args: Vec<&str> = parts_iter.collect();

    match cmd_l.as_str() {
        "cd" => {
            let target = args.get(0).map(|s| PathBuf::from(s)).unwrap_or_else(|| PathBuf::from("."));
            if let Err(e) = env::set_current_dir(&target) {
                eprintln!("cd: {}", e);
            }
            return Ok(());
        }
        "exit" | "quit" => {
            std::process::exit(0);
        }
        "alias" => {
            if args.is_empty() {
                if let Some(ref aliases) = cfg.aliases {
                    for (k, v) in aliases {
                        println!("{}='{}'", k, v);
                    }
                }
                return Ok(());
            }
            let name = args[0];
            if args.len() == 1 {
                if let Some(ref aliases) = cfg.aliases {
                    if let Some(val) = aliases.get(name) {
                        println!("{}='{}'", name, val);
                    } else {
                        println!("alias: {} not found", name);
                    }
                } else {
                    println!("no aliases configured");
                }
                return Ok(());
            }
            let value = line.split_whitespace().skip(2).collect::<Vec<_>>().join(" ");
            let aliases = cfg.aliases.get_or_insert_with(HashMap::new);
            aliases.insert(name.to_string(), value);
            if let Err(e) = save_config(cfg) { eprintln!("Failed to save config: {:?}", e); }
            return Ok(());
        }
        "unalias" => {
            if args.is_empty() {
                eprintln!("unalias: requires an argument");
                return Ok(());
            }
            let name = args[0];
            if let Some(ref mut aliases) = cfg.aliases {
                if aliases.remove(name).is_some() {
                    let _ = save_config(cfg);
                } else {
                    eprintln!("unalias: {}: not found", name);
                }
            } else {
                eprintln!("no aliases configured");
            }
            return Ok(());
        }
        "reload" | "source" => {
            *cfg = load_config();
            return Ok(());
        }
        "prompt" => {
            let value = line.split_whitespace().skip(1).collect::<Vec<_>>().join(" ");
            if value.is_empty() {
                println!("{}", cfg.prompt.clone().unwrap_or_else(|| "driveshell> ".to_string()));
                return Ok(());
            }
            cfg.prompt = Some(value);
            if let Err(e) = save_config(cfg) { eprintln!("Failed to save config: {:?}", e); }
            return Ok(());
        }
        "init" => {
            // create ~/.driveshell and plugins dir, write example config and plugins
            if let Some(mut base) = get_home_dir() {
                base.push(".driveshell");
                let plugins_dir = base.join("plugins");
                if let Err(e) = fs::create_dir_all(&plugins_dir) {
                    eprintln!("Failed to create plugins directory: {:?}", e);
                    return Ok(());
                }
                // write config if missing
                let rc = get_home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".driveshellrc");
                if !rc.exists() {
                    if let Err(e) = fs::write(&rc, EXAMPLE_CONFIG) {
                        eprintln!("Failed to write {}: {:?}", rc.display(), e);
                    } else {
                        println!("Wrote {}", rc.display());
                    }
                } else {
                    println!("{} already exists, skipping", rc.display());
                }
                // write example plugins
                let sh_path = plugins_dir.join("echo.sh");
                let bat_path = plugins_dir.join("echo.bat");
                let _ = fs::write(&sh_path, EXAMPLE_ECHO_SH);
                let _ = fs::write(&bat_path, EXAMPLE_ECHO_BAT);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&sh_path, fs::Permissions::from_mode(0o755));
                }
                println!("Initialized {} and example plugins in {}", base.display(), plugins_dir.display());
            } else {
                eprintln!("Could not find home directory to initialize");
            }
            return Ok(());
        }
        "help" => {
            println!("Built-in commands:");
            println!("  cd [dir]             Change directory");
            println!("  alias [name [value]] List or set aliases");
            println!("  unalias name         Remove alias");
            println!("  prompt [value]       Show/set prompt (supports {{cwd}} and {{user}})");
            println!("  reload|source        Reload configuration from ~/.driveshellrc");
            println!("  refresh              Refresh completion cache and plugins");
            println!("  init                 Initialize ~/.driveshell with examples");
            println!("  exit, quit           Exit driveshell");
            return Ok(());
        }
        _ => {}
    }

    if let Some(ref aliases) = cfg.aliases {
        if let Some(repl) = aliases.get(cmd) {
            let rest = args.join(" ");
            line = if rest.is_empty() { repl.clone() } else { format!("{} {}", repl, rest) };
        }
    }

    #[cfg(target_os = "windows")]
    {
        let status = Command::new("cmd")
            .arg("/C")
            .arg(&line)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status();
        if let Err(e) = status {
            eprintln!("Error executing command: {}", e);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let status = Command::new("sh")
            .arg("-c")
            .arg(&line)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status();
        if let Err(e) = status {
            eprintln!("Error executing command: {}", e);
        }
    }

    Ok(())
}

fn main() -> Result<()> {
    let mut cfg = load_config();
    // load plugins and build command list
    let mut plugins = load_plugins();

    let mut builtins = vec![
        "cd".to_string(),
        "init".to_string(),
        "exit".to_string(),
        "quit".to_string(),
        "alias".to_string(),
        "unalias".to_string(),
        "prompt".to_string(),
        "reload".to_string(),
        "source".to_string(),
        "help".to_string(),
        "refresh".to_string(),
    ];

    // include aliases in command list
    if let Some(ref aliases) = cfg.aliases {
        for k in aliases.keys() {
            builtins.push(k.clone());
        }
    }

    // include plugin names
    for k in plugins.keys() {
        builtins.push(k.clone());
    }

    let helper = ShellHelper::new(builtins.clone());
    let mut rl = RlEditor::<ShellHelper, DefaultHistory>::new()?;
    rl.set_helper(Some(helper));
    // ensure helper has up-to-date commands and PATH cache
    if let Some(h) = rl.helper_mut() { h.refresh(&cfg, &plugins); }

    let history_path = get_home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".driveshell_history");
    let _ = rl.load_history(&history_path);
    loop {
        let prompt = format_prompt(&cfg);
        match rl.readline(&prompt) {
            Ok(line) => {
                if let Err(e) = rl.add_history_entry(line.as_str()) {
                    eprintln!("History error: {:?}", e);
                }

                // parse first token to handle plugin invocation and reload
                let mut parts = line.split_whitespace();
                let first = parts.next().unwrap_or("");
                let first_l = first.to_ascii_lowercase();

                // Intercept `help` early to avoid delegating to the OS shell's help
                if first_l == "help" {
                    if let Some(next_tok) = parts.next() {
                        if next_tok == "--full" || next_tok == "-f" {
                            // show the OS help for the (optional) next argument
                            if let Some(cmd_arg) = parts.next() {
                                #[cfg(target_os = "windows")]
                                {
                                    let _ = Command::new("cmd")
                                        .arg("/C")
                                        .arg("help")
                                        .arg(cmd_arg)
                                        .stdin(Stdio::inherit())
                                        .stdout(Stdio::inherit())
                                        .stderr(Stdio::inherit())
                                        .status();
                                }
                                #[cfg(not(target_os = "windows"))]
                                {
                                    // try man, then fall back to `cmd --help`
                                    if Command::new("man").arg(cmd_arg).status().is_err() {
                                        let _ = Command::new("sh").arg("-c").arg(format!("{} --help", cmd_arg))
                                            .stdin(Stdio::inherit())
                                            .stdout(Stdio::inherit())
                                            .stderr(Stdio::inherit())
                                            .status();
                                    }
                                }
                            } else {
                                // no argument: on windows show help, on unix nothing sensible
                                #[cfg(target_os = "windows")]
                                {
                                    let _ = Command::new("cmd")
                                        .arg("/C")
                                        .arg("help")
                                        .stdin(Stdio::inherit())
                                        .stdout(Stdio::inherit())
                                        .stderr(Stdio::inherit())
                                        .status();
                                }
                                #[cfg(not(target_os = "windows"))]
                                {
                                    println!("No full help available. Try 'help <command>' or install man pages.");
                                }
                            }
                            continue;
                        }

                        // normal help for a specific command or alias/plugin
                        let arg_l = next_tok.to_ascii_lowercase();
                        match arg_l.as_str() {
                            "cd" => { println!("cd [dir] - Change directory"); }
                            "alias" => { println!("alias [name [value]] - List or set aliases"); }
                            "unalias" => { println!("unalias name - Remove alias"); }
                            "refresh" => { println!("refresh - Refresh completion cache and plugins"); }
                            "prompt" => { println!("prompt [value] - Show/set prompt (supports {{cwd}} and {{user}})"); }
                            "reload" | "source" => { println!("reload|source - Reload configuration from ~/.driveshellrc"); }
                            "exit" | "quit" => { println!("exit, quit - Exit driveshell"); }
                            other => {
                                if plugins.contains_key(other) {
                                    println!("Plugin '{}': external executable in ~/.driveshell/plugins", other);
                                } else if cfg.aliases.as_ref().map_or(false, |a| a.contains_key(other)) {
                                    if let Some(val) = cfg.aliases.as_ref().and_then(|a| a.get(other)) {
                                        println!("Alias '{}': {}", other, val);
                                    }
                                } else {
                                    println!("No help for '{}'", other);
                                }
                            }
                        }
                    } else {
                        println!("Built-in commands:");
                        println!("  cd [dir]             Change directory");
                        println!("  alias [name [value]] List or set aliases");
                        println!("  unalias name         Remove alias");
                        println!("  prompt [value]       Show/set prompt (supports {{cwd}} and {{user}})");
                        println!("  reload|source        Reload configuration from ~/.driveshellrc");
                        println!("  init                 Initialize ~/.driveshell with examples");
                        println!("  exit, quit           Exit driveshell");
                    }
                    continue;
                }

                if first_l == "reload" || first_l == "source" {
                    cfg = load_config();
                    plugins = load_plugins();
                    if let Some(h) = rl.helper_mut() { h.refresh(&cfg, &plugins); }
                    continue;
                }

                // plugin invocation precedence: do not trigger if builtin or alias
                let is_builtin = ["cd","exit","quit","alias","unalias","prompt","reload","source","help"]
                    .contains(&first_l.as_str());
                let is_alias = cfg.aliases.as_ref().map_or(false, |a| a.contains_key(first));
                if !is_builtin && !is_alias {
                    if let Some(path) = plugins.get(&first_l) {
                        // call plugin executable with remaining args and a small plugin env API
                        let args: Vec<&str> = parts.collect();
                        let cwd_env = env::current_dir().ok().and_then(|p| p.to_str().map(|s| s.to_string())).unwrap_or_else(|| ".".to_string());
                        let user_env = env::var("USER").or_else(|_| env::var("USERNAME")).unwrap_or_else(|_| "user".to_string());
                        let prompt_env = cfg.prompt.clone().unwrap_or_else(|| "driveshell> ".to_string());
                        let status = Command::new(path)
                            .args(&args)
                            .env("DRIVESHELL_CWD", cwd_env)
                            .env("DRIVESHELL_USER", user_env)
                            .env("DRIVESHELL_PROMPT", prompt_env)
                            .env("DRIVESHELL_PLUGIN", first_l.clone())
                            .stdin(Stdio::inherit())
                            .stdout(Stdio::inherit())
                            .stderr(Stdio::inherit())
                            .status();
                        if let Err(e) = status { eprintln!("Plugin error: {:?}", e); }
                        continue;
                    }
                }

                if let Err(e) = run_command_line(&line, &mut cfg) {
                    eprintln!("Command error: {:?}", e);
                }
                // If user initialized plugins, reload them into the helper
                if first_l == "init" {
                    plugins = load_plugins();
                    if let Some(h) = rl.helper_mut() { h.refresh(&cfg, &plugins); }
                }
            }
            Err(ReadlineError::Interrupted) => { break; }
            Err(ReadlineError::Eof) => { break; }
            Err(err) => { eprintln!("Readline error: {:?}", err); break; }
        }
    }
    let _ = rl.save_history(&history_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_fuzzy_match_basic() {
        assert!(fuzzy_match("completion", "cmp"));
        assert!(fuzzy_match("git-status", "gs"));
        assert!(!fuzzy_match("abc", "acb"));
    }

    #[test]
    fn test_format_prompt_replaces() {
        let mut cfg = Config::default();
        cfg.prompt = Some("{user}@{cwd}$ ".to_string());
        let out = format_prompt(&cfg);
        assert!(!out.contains("{user}"));
        assert!(!out.contains("{cwd}"));
        assert!(out.contains("$") || out.contains(">") );
    }

    #[test]
    fn smoke_tests() {
        // Use a single temporary HOME for both init and alias/prompt persistence
        let td = tempdir().expect("tempdir");
        let tmp = td.path().to_path_buf();
        let tmp_s = tmp.to_str().unwrap().to_string();
        // save originals
        let orig_home = std::env::var_os("HOME");
        let orig_up = std::env::var_os("USERPROFILE");
        let orig_dh = std::env::var_os("DRIVESHELL_HOME");
        std::env::set_var("HOME", &tmp_s);
        std::env::set_var("USERPROFILE", &tmp_s);
        std::env::set_var("DRIVESHELL_HOME", &tmp_s);

        // call init
        let mut cfg = Config::default();
        let _ = run_command_line("init", &mut cfg);

        // check that .driveshell and plugins exist
        let mut base = tmp.clone(); base.push(".driveshell");
        assert!(base.exists() && base.is_dir());
        let mut plugins = base.clone(); plugins.push("plugins");
        assert!(plugins.exists() && plugins.is_dir());

        // plugins should contain echo.sh or echo.bat depending on platform
        let sh = plugins.join("echo.sh");
        let bat = plugins.join("echo.bat");
        assert!(sh.exists() || bat.exists());

        // load_plugins should discover at least one plugin named "echo"
        let map = load_plugins();
        assert!(map.contains_key("echo"));

        // set prompt and alias
        let _ = run_command_line("prompt {user}:{cwd}$", &mut cfg);
        let _ = run_command_line("alias hi echo hello", &mut cfg);

        // reload config from disk
        let loaded = load_config();
        assert!(loaded.prompt.is_some());
        assert!(loaded.aliases.is_some());
        let aliases = loaded.aliases.unwrap();
        assert!(aliases.contains_key("hi"));

        // restore env
        if let Some(v) = orig_home { std::env::set_var("HOME", v); } else { std::env::remove_var("HOME"); }
        if let Some(v) = orig_up { std::env::set_var("USERPROFILE", v); } else { std::env::remove_var("USERPROFILE"); }
        if let Some(v) = orig_dh { std::env::set_var("DRIVESHELL_HOME", v); } else { std::env::remove_var("DRIVESHELL_HOME"); }
    }
}
