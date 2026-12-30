# Changelog

## [Unreleased]

### Added

- Show local time in prompts with `{time}` and customize its format with `prompt.time.format`.

### Changed

- In vi insert mode, `Esc` now closes an open menu first and leaves insert mode on the second press. In Emacs mode, `Ctrl+G` closes an open menu (#582).

### Fixed

- arf now exits when its terminal disappears while it waits for input, instead of using a full CPU core indefinitely. In rare cases it can still keep running (#582).

## [0.7.4] - 2026-12-19

### Added

- `PageUp` and `PageDown` now page through the completion menu. Outside a menu, `PageUp` jumps to the oldest history entry matching what you typed, and `PageDown` returns to the line you were typing (#566).
- History suggestions now also appear when the cursor is just before brackets or quotes inserted by `auto_match`, such as inside `f()`. Accepting one does not double the closers (#568).

### Changed

- Shell completion scripts from `arf completions <shell>` now get candidates from the installed arf, such as the R versions rig has installed for `--with-r-version`. Regenerate scripts created by earlier versions (#564).
- `arf --help` and subcommand help pages now use a new layout (#564).
- On Windows, command-line paths containing an unpaired surrogate are now rejected. Use the matching environment variable (`ARF_CONFIG`, `ARF_R_HOME` or `ARF_HISTORY_DIR`) instead (#564).

### Fixed

- fish completion now works with fish 4, including after `--r-home` and `--r-provider` (#564).
- Shell completion no longer offers hidden options (#564).
- An empty `ARF_HISTORY_DIR` no longer breaks commands that do not use history, such as `arf completions` and `arf ipc` (#564).
- `--history-dir` and `ARF_HISTORY_DIR` now accept paths that are not valid UTF-8, as `--config` and `--r-home` already do (#564).
- Commands typed ahead while R is busy now all run in order, instead of only the first (#566).

## [0.7.3] - 2026-12-14

### Added

- **Experimental:** Set `mode = "prefer-static"` under `[experimental.r_completion.static.exports]` to complete `pkg::` names from installed package metadata without loading the namespace (#554, #555).
  - Both prefix and fuzzy completion include lazy-loaded datasets and use stored function types to add parentheses.
  - For loaded namespaces or incomplete metadata, arf asks R for candidates.

### Changed

- Prebuilt GNU/Linux binaries for x86_64 and ARM64 now support glibc 2.28 and later (#542, #548).
- Tab completion now checks whether to add parentheses to plain names, `pkg::name`, and `pkg:::name` without evaluating those candidates (#553, #556).
  - This avoids loading datasets, forcing promises, or running active bindings just to check the type.
  - arf still adds parentheses to recognized package functions and leaves them off when the type is unknown.

### Removed

- Removed static musl binaries because they cannot load R. The Linux installer now rejects systems with glibc older than 2.28 (#542, #546).

### Fixed

- On Windows, loading rgl no longer causes the prompt and other stderr output to disappear in prebuilt binaries (#536, #543).
- If arf finds the R shared library but cannot load it, the startup error now includes the library path and the system loader's message (#542, #545).
- Tab completion no longer creates or overwrites global objects such as `length` when a candidate is a replacement function such as `length<-.difftime` (#550).
- On Windows, arf now exits with an error suggesting a deeper location when `arf.exe` is too close to the drive root (e.g. `D:\arf\arf.exe`), instead of R showing an "Installation problem" dialog (#558, #559).
- **Experimental:** Fuzzy `pkg::` completion now offers lazy-loaded datasets such as `datasets::mtcars` (#549).

## [0.7.2] - 2026-11-20

### Added

- **Experimental:** IPC `evaluate` accepts `execution_timeout_ms` (CLI: `arf ipc eval --execution-timeout`), a deadline after which a running evaluation is interrupted. Servers that support it advertise `eval_execution_timeout` (#519).

### Fixed

- Tab completion after `$` no longer evaluates active bindings (#528).
- **Experimental:** Visible IPC evaluations now distinguish R errors from caught interrupts and report errors under `options(error = recover)` (#520).
- **Experimental:** Repeated unanswerable console reads, such as those from `menu()`, now raise an R error in IPC evaluations and handler calls; code that catches the error and retries can still continue indefinitely (#518).
- **Experimental:** Forked R workers, such as those of `parallel::mclapply()`, no longer crash on macOS when they print output while the IPC server is running (#521).

## [0.7.1] - 2026-11-14

### Added

- **Experimental:** `arf ipc call` calls a handler exposed by the session from the command line (#515).
- **Experimental:** IPC `call` accepts `execution_timeout_ms`, a deadline that requests a cooperative interrupt of a running handler. The call fails with `HANDLER_EXECUTION_TIMEOUT` (`-32019`) if the interrupt escapes the handler; a handler that catches it and returns a value succeeds. Servers that support it advertise `call_execution_timeout` (#515).

### Changed

- **Experimental/Breaking:** `readline()`, menus, `browser()`, and other console reads inside an IPC handler now receive EOF, as in silent `evaluate` (#515).

## [0.7.0] - 2026-11-09

### Added

- `arf history migrate` copies history from the previous default location to the current one, skipping duplicates and leaving the old files in place. Use `--dry-run` to preview (#454, #455).
- **Experimental:** IPC clients can keep a connection open with `attach` and receive events from the session as they happen, so editors and other tools can follow it without polling (#465, #466, #468, #469, #470, #471, #472, #496, #497).
  - `arf ipc attach` bridges such a connection over stdin/stdout, with optional event subscriptions. Closing stdin ends the bridge while leaving the R session running (#496).
  - R code can publish its own events with `arf_publish_event`.
  - Subscribers receive `arf.execution_completed` when terminal input or IPC user code finishes. Responses include an execution ID that matches it.
  - Subscribers receive R stdout and stderr through `arf.console_output`, followed by the matching completion event (#497).
  - Sessions can expose named R functions ("handlers") for IPC clients to call with JSON arguments, with `--ipc-expose` at startup or later with `:ipc expose` after the user confirms. Handlers are not subject to the code evaluation policy, so expose only functions that validate their arguments.
- **Experimental:** `arf ipc interrupt [--pid] [--execution-id]` and the JSON-RPC `interrupt` method can request interruption of an active IPC evaluation while keeping the R session alive (#489).
- **Experimental:** `arf ipc r-help search` searches installed R help topics and `arf ipc r-help show` retrieves Markdown pages without evaluating R, including while R is busy (#499).
- **Experimental:** IPC `evaluate` responses include `status` (`ok`, `error`, `interrupted`, or `unknown`), matching the execution completion event so clients can detect errors in visible evaluations (#494).
- **Experimental:** arf can start R from a Pixi environment or a rig project (#407, #411, #412, #419, #420, #423).
  - `{ provider = "pixi" }` in `experimental.r_source_overrides` uses R from the active Pixi environment, such as under `pixi run arf`, without requiring rig (#407).
  - `{ provider = "rig-project" }` uses R from a synchronized `rig proj` project in the current directory (#419, #420).
  - `--r-provider` and `ARF_R_PROVIDER` select `pixi` or `rig-project` explicitly. Unlike configured overrides, an unavailable provider is an error rather than a fallback (#411, #420).
  - `arf r resolve` and `arf headless --json` report the selected provider, where it was requested, and its details; failed explicit provider requests include a `reason_code` (#412, #423).
- **Experimental:** The `history_runtime` object in `arf headless --json` output includes a `source` field reporting where the history directory came from (`default`, `legacy_default`, `explicit`, or `volatile`) (#455).

### Changed

- **Breaking:** The default history location has moved on Linux and Windows (#455, #456).
  - Linux: `$XDG_STATE_HOME/arf/history` (`~/.local/state/arf/history`), previously `$XDG_DATA_HOME/arf/history` (`~/.local/share/arf/history`).
  - Windows: `%LOCALAPPDATA%\arf\history`, previously `%APPDATA%\arf\history`.
  - Existing history is kept. While only the old location has history, arf keeps using it and warns at startup. Run `arf history migrate` to copy it; arf then uses the new location. If both locations have history, the new one is used. The old files are left in place, and older arf versions keep using them.
  - macOS and explicit history directories (`--history-dir`, `ARF_HISTORY_DIR`, `history.mode = { dir = ... }`) are not affected.
- **Breaking:** `arf -e` and `arf -f` now exit with status 1 when R code fails to parse or raises an error, as Rscript does. Previously they printed the error and exited with status 0 (#422).
- **Breaking:** `--r-home` and `--with-r-version` now take precedence over `ARF_R_HOME` and `ARF_R_VERSION`, and setting both environment variables without either option is an error. Unset one of them or pass the option instead (#408).
- **Experimental/Breaking:** `experimental.r_source_overrides` entries use the `provider` key instead of `type`. Rename `type` to `provider` in your configuration (#409).
- **Experimental/Breaking:** `arf headless --json` now reports only `state` in `r_source_override`. Read selection details from `r_source_selection` and the running R version from `r_version` (#476).
- **Experimental/Breaking:** Headless IPC `send` and `eval --visible` now run code through R's normal REPL, so task callbacks (`addTaskCallback()`), autoprinting, and `.Last.value` behave as in interactive R (#450).
  - Visible `eval` responses leave `value` and `error` null; printed output appears in `stdout` and errors in `stderr`. Use silent `eval` to get a value.
  - `send` returns an `accepted` acknowledgment instead of reporting evaluation success. Subscribe to `arf.execution_completed` to learn when it finishes.
  - `readline()`, menus, `browser()`, and other nested console reads receive EOF instead of consuming further IPC requests.
  - The session stops with a diagnostic if the main and continuation prompt options are not distinct, non-empty strings or resemble `browser()` prompts. `--no-echo` is unsupported.
- **Experimental/Breaking:** Headless IPC history records each non-whitespace code request when execution begins, including silent `evaluate`, and adds its exit status once known. Interactive history still records only visible `send` and `eval --visible` (#451).
- **Experimental/Breaking:** IPC now rejects code containing a NUL character with an error in both interactive and headless sessions (#451).
- `:switch` now replaces earlier R version and provider options instead of adding to them, and the new session applies rig project activation afresh (#417).
- R source overrides now try later entries when rig is unavailable, and show a single notice if all of them fail (#407).
- Checking an R installation's home directory during startup and `arf r resolve` now times out instead of waiting indefinitely (#407).
- The interactive help browser stays responsive while searching large help indexes (#404).

### Fixed

- `arf -e` and `arf -f` accept R code with CRLF line endings (#422).
- On Windows, Renviron files are read only once at startup and are skipped with `--no-environ` and `--vanilla` (#415).
- R's documentation, share, and include directories are found for installations whose `R` script refers to `${R_HOME}` (#415).
- On macOS, the selected R's own libraries take priority when loading, and switching R versions restores the original library search path (#416).
- After changing directories, `:restart` no longer keeps stale R directory paths from the previous R installation (#421).
- The help and history browsers show their header row again instead of scrolling it off the screen (#433).
- Ctrl+C during `readline()`, `menu()`, or `browser()` now follows R's interrupt behavior (#478).
- **Experimental:** On Unix, password prompts during silent `arf ipc eval` receive EOF instead of waiting for terminal input (#506).
- **Experimental:** The `R_NOT_AT_PROMPT` hint from `arf ipc` now points to the arf terminal instead of suggesting `arf ipc send "Q"`, which is rejected in that state (#506).
- **Experimental:** IPC response timeouts now return `TIMEOUT` (`-32007`) with the applied `timeout_ms`, allowing clients to distinguish them from internal errors. Evaluation timeouts must be positive and do not interrupt R execution (#495).
- **Experimental:** Unix IPC sessions no longer delete a different file or socket that replaced theirs at the same path when they exit (#477).
- **Experimental:** On Windows, an IPC `send` approval prompt shown right after pressing Enter is no longer declined automatically (#429).
- **Experimental:** On macOS, `arf ipc` commands no longer intermittently report a transport error after the session has already handled the request (#432).

## [0.6.0] - 2026-10-08

### Added

- `ARF_CONFIG` selects a configuration file when `--config` is omitted, before falling back to the platform default; `:info` shows the selected file and source (#402).
- The native help viewer, including pages opened from `:help`, now supports:
  - Page-local search (#391).
  - Keyboard navigation through R help links and back to previously viewed topics within the same viewer session (#393, #394, #395, #396, #397).
- **Experimental:** Opt-in integration opens interactive R help results such as `?mean` in arf's native help pager when enabled with `[experimental.r_help] viewer = "auto"` and `utils`' standard S3 printer is still registered. The default `"r"` leaves help display to R; existing custom printers are preserved, and unsupported or unavailable requests fall back to R's printer (#384).

### Changed

- **Breaking:** Safe command outcome tracking now requires `R_existsVarInFrame`. Without this API, including on R versions older than 4.2, command outcomes remain unavailable, history exit statuses are `NULL`, the prompt shows no status symbol with its normal color, and history-forget does not advance (#381).

### Fixed

- Normal `arf` startup now preserves R's detected C stack limit, allowing recoverable C stack overflow errors without disabling R's stack checks (#380).
- Interactive command outcomes are left unavailable when the `options(error)` handler or arf's tracking state changes, preserving `NULL` history statuses, clearing the prompt status symbol, and avoiding incorrect history-forget updates (#381).
- The `:help` browser prefers fuzzy matches with matching capitalization while retaining case-insensitive alternatives (#382).
- The existing 1000ms completion timeout floor now applies to all R completion paths in function calls and namespace access, preventing missing candidates when a short timeout is configured (#392).

## [0.5.3] - 2026-09-27

### Added

- **Experimental:** Opt-in static formal-name completion for qualified calls such as `stats::lm(` uses installed package metadata and stored code; enable it with `[experimental.r_completion.static.formals] mode = "prefer-static"`, with exact package/function exclusions and automatic fallback to R completion (#356).
- Newly created history databases and unified exports now carry versioned arf artifact metadata, so imports can identify artifact types independently of filenames while retaining legacy filename detection (#377).

### Changed

- The `:help` browser now indexes installed help metadata without opening compiled help databases, searches all page aliases, and keeps help topics available when unrelated package metadata is missing or damaged (#375).

### Fixed

- `arf history schema` and `:history schema` now show the effective history directory selected by `--history-dir`, `ARF_HISTORY_DIR`, or configuration, including platform-correct database paths (#376).
- The Rd help viewer now renders descriptions using headings, so pages with definition lists such as `ggplot2::Coord` display correctly (#374).
- Configuration warnings are no longer duplicated across startup re-exec, and `arf config check` reports deprecated keys without failing validation (#364).
- Windows IPC approval prompts now enter raw terminal mode before accepting input, so Ctrl+C reliably rejects the prompt and returns to the REPL (#361).
- Auto-pairing now uses reedline's live editor buffer, fixing stale state and improving behavior with raw strings, history recall, and pasted input (#330).

## [0.5.2] - 2026-09-11

### Fixed

- Restored the original Unix terminal mode after the first interactive reedline input so terminal security indicators are not triggered by a startup-only `ECHO` suppression state (#352).

## [0.5.1] - 2026-09-01

### Added

- **Experimental:** Opt-in `json-key` R source override provider for reading a version from JSON files such as `renv.lock` (`{ type = "json-key", file = "renv.lock", key = "R.Version" }`) (#321).

### Fixed

- A continuation prompt set with `options(continue = ...)` is now classified correctly, so history recording, formatting, and display no longer treat continuation lines as new top-level input. When `prompt` and `continue` are set to the same string, arf warns that the two cannot be told apart (#327, #328).
- Vi pending character motions now correctly accept `v` as the motion character instead of entering visual mode (#329).
- **Experimental:** IPC PID file ownership and handoff now preserve tracking across interactive `:restart` and `:switch`; relative paths and loader re-exec are preserved across the replacement (#342).

## [0.5.0] - 2026-08-19

### Added

- **Experimental:** `arf ipc session` and `arf headless --json` now report an `ipc_policy` object describing the active IPC policy, including the silent-eval allowlist and whether visible requests require human approval. `:info` meta command shows the same information for the running session. `arf ipc list` remains discovery-only; use `arf ipc session` to inspect policy details (#316).

### Changed

- **Breaking:** Reprex mode is now a single three-state setting (`off`, `on`, or `format`) instead of separate reprex and auto-format switches (#318, #319).
  - Set the startup mode with `[startup] reprex`, start arf in it with `--reprex=<off|on|format>`, and switch during a session with `:reprex on|off|format`.
  - Static reprex settings moved from `[mode.reprex]` to a top-level `[reprex]` table, which also gained the `formatter` setting.
  - `format` mode now passes code to the formatter over stdin instead of writing a temporary file, and supports the [Arity](https://github.com/jolars/arity) CLI alongside the [Air](https://github.com/posit-dev/air) CLI. Air 0.9.0 or later and Arity 0.18.0 or later are supported; formatter configuration is discovered from arf's working directory.
  - `formatter = "auto"` (the default) prefers Air and then Arity when available. Explicit `"air"` or `"arity"` selections are strict and never fall back to the other backend.
  - If formatting fails, arf reports the formatter's stderr and does not evaluate the unformatted code.
  - The old keys and the `--auto-format`, `:autoformat`, and `:format` interfaces are removed without compatibility aliases. `arf config check` reports all removed reprex keys in a single run.
- **Breaking:** History storage now has explicit persistent and volatile modes, selected with `[history] mode` (#314).
  - `--no-history` now means volatile, session-only history rather than no history: recall, search, the browser, metadata, and IPC history queries all keep working, but nothing is read from or written to disk.
  - When a persistent database cannot be opened, arf falls back to volatile history and reports why instead of silently continuing without history. `:info`, startup warnings, and the `history_runtime` object in headless JSON carry the cause.
  - `history.disabled` and top-level `history.dir` are still accepted with a migration warning when `mode` is omitted. With an explicit `mode`, `disabled` is ignored and reported, while top-level `dir` is an error.
- Meta command classification is now stored in history (#312).
- **Experimental/Breaking:** `arf ipc eval` without `--visible` now refuses R code unless every function it calls is allowlisted, so a program with access to the socket can no longer use this path to run arbitrary function calls in the session. Literals and object references still evaluate without configuration. Allow calls with `[ipc.eval].allowed_functions` or `--ipc-eval-allow-function`, or opt out for a session with `--ipc-eval-unrestricted` at startup. The check is syntactic, not an R sandbox (#303).
- **Experimental/Breaking:** `arf ipc send` and `arf ipc eval --visible` now show the submitted code and ask for confirmation before running it in an interactive REPL. `:ipc send-policy allow` disables the prompt until arf restarts. Headless sessions run visible requests immediately, and the eval allowlist does not apply to either visible path (#303).
- **Experimental/Breaking:** `session_type` is now required in session metadata. Session files written by an older arf that lack this field are no longer accepted by `arf ipc list` or other client commands. Such files are deleted once their process is gone and left untouched while it is still running (#317).

#### Migration Guide

If you have a configuration file from 0.4.x, apply the following changes. `arf config check` reports removed reprex keys, and arf warns at startup about deprecated history keys.

| 0.4.x key                                                       | 0.5.0 key                                 |
| --------------------------------------------------------------- | ----------------------------------------- |
| `startup.mode.reprex = true`                                    | `startup.reprex = "on"`                   |
| `startup.mode.reprex = true` + `startup.mode.autoformat = true` | `startup.reprex = "format"`               |
| `mode.reprex.comment`                                           | `reprex.comment`                          |
| `prompt.indicators.autoformat`                                  | `prompt.indicators.reprex_format`         |
| `history.disabled = true`                                       | `history.mode = "volatile"`               |
| `history.dir = "/custom/path"`                                  | `history.mode = { dir = "/custom/path" }` |

**Before (0.4.x):**

```toml
[startup.mode]
reprex = true
autoformat = true

[mode.reprex]
comment = "#> "

[prompt.indicators]
reprex = "[reprex] "
autoformat = "[format] "

[history]
disabled = false
dir = "/custom/path"
```

**After (0.5.0):**

```toml
[startup]
reprex = "format"   # "off", "on", or "format"

[reprex]
comment = "#> "
formatter = "auto"  # "auto", "air", or "arity"

[prompt.indicators]
reprex = "[reprex] "
reprex_format = "[format] "

[history]
mode = { dir = "/custom/path" }   # or "persistent" / "volatile"
```

The command-line and meta command interfaces changed accordingly:

| 0.4.x                    | 0.5.0                       |
| ------------------------ | --------------------------- |
| `--reprex`               | `--reprex=on`               |
| `--reprex --auto-format` | `--reprex=format`           |
| `:reprex` (toggle)       | `:reprex on`, `:reprex off` |
| `:autoformat`, `:format` | `:reprex format`            |

### Fixed

- A command that prompted for input (`readline()`, `menu()`, `browser()`) recorded its success or failure against the answer typed at that prompt instead of against the command itself (#312).
- A history database error while saving a command no longer aborts the session (#312).
- Importing an arf history database now preserves session, hostname, working directory, duration, exit status, and metadata instead of only the command and timestamp (#313).
- Re-importing a source repairs those columns on entries an earlier import left empty without replacing values already recorded (#313).
- Importing a history database no longer writes to the source database (#313).
- Importing a file that is not an arf history database now reports an error instead of silently importing nothing (#313).
- macOS binaries no longer fail to start with a missing `liblzma` library error (#304).
- **Experimental:** IPC approval prompts previously showed only the first few hundred characters of submitted code while arf ran all of it, allowing executable code to be hidden beyond the visible portion. The prompt now shows the complete submitted code with control characters escaped (#315).

## [0.4.5] - 2026-08-01

### Added

- `ARF_R_HOME` and `ARF_R_VERSION` can now select the R installation through environment variables (#271).
- `--with-r-version` and `:switch` now accept version ranges (`^4.4`, `~4.4`, `>=4.3, <5.0`, `*`) in addition to exact and partial version numbers such as `4.4.2` and `4.4` (#271). Range operators come from the convention Cargo and npm use; R's own version numbers are plain `major.minor.patch` releases, so prerelease identifiers and build metadata are rejected.
- **Experimental:** arf can now read the R version a project has pinned and start that version instead of the configured default (#271, #288).
  It is opt-in through `experimental.r_source_overrides` in the `arf.toml` config.

  For example, the following configuration looks for two TOML files named `rproject.toml` and `rproj.toml` in the current directory, in order:

  ```toml
  [experimental]
  r_source_overrides = [
    { type = "toml-key", file = "rproject.toml", key = "project.r_version" },
    { type = "toml-key", file = "rproj.toml", key = "r.version" },
  ]
  ```

  If arf finds an R version defined in one of these files, it will select a matching version from the list of versions installed by rig and start that R.
  If none of them yields a matching version, arf falls back to the R selected by `startup.r_source`.

  The first of the two, `rproject.toml`, is used by [rv](https://a2-ai.github.io/rv-docs/).
  It looks like this:

  ```toml
  [project]
  r_version = "4.4"
  ```

  The second, `rproj.toml`, is a draft proposal from [Tidyup 9](https://github.com/tidyverse/tidyups/pull/31).
  Unlike rv's `rproject.toml`, it also supports Cargo-style version ranges:

  ```toml
  [r]
  version = ">= 4.1.0, < 4.5.0"
  ```

  For now, it seems neither of these formats is widely adopted, so arf introduces a generic `toml-key` type that allows us to specify the filename and key path and supports Cargo-style version ranges.
  Of course, we can also support other TOML files with different names and keys for specifying the R version.

- **Experimental:** `arf ipc list` now reports a `session_type` field (`"headless"` or `"interactive"`) for each session, so external clients can tell an agent-started headless session from an interactive REPL a person is using before sending it a `shutdown`. Sessions started by an older arf report `null`, which clients should treat as unknown (#283).
- **Experimental:** `arf ipc session`, `arf ipc list`, and `arf headless --json` now report `r_home`, the R installation the session is using, so an editor can use the same R instead of discovering one for itself. Sessions started by an older arf omit it, which clients should treat as unknown (#294).
- **Experimental:** `arf r resolve` lets external tools such as editors learn which R arf would use without starting R. It always emits JSON on success (#290, #291, #293).

### Changed

- Partial version numbers passed to `--with-r-version` and `:switch` (e.g. `4.4`) now match only that release series (`4.4.x`) instead of any version starting with the same text (#271).

### Fixed

- arf could fail to start a different R version when `R_HOME` was set in the environment to point at another R installation (#295).
- Switching R versions with `:switch` no longer leaves stale `.libPaths()` entries from the previous R version, including after a `:restart`. R-related variables you set before starting arf are kept, apart from `R_HOME` and `LD_LIBRARY_PATH`, which are always removed. `:restart` still leaves the environment untouched (#295).
- Flags placed before a subcommand no longer get silently ignored; arf now reports the error and explains where the flag belongs (#275).
- **Experimental:** Commands sent with `arf ipc send` are now recorded in the history database, so they can be recalled with Ctrl+R, the history browser, and the up arrow like typed commands. Previously they were echoed and evaluated but only saved in some cases, depending on when the request arrived (#268).
- **Experimental:** IPC requests containing incomplete R expressions are now rejected before they can enter the continuation prompt.

## [0.4.4] - 2026-07-26

### Changed

- Tab completion of package names and the `:help` browser (search and rendering) are now noticeably faster, especially with many installed packages, since they read R's on-disk package metadata directly instead of evaluating R code for most lookups (#257).
- The `:help` browser now renders the Arguments section as a list instead of a table, so argument descriptions containing bullet lists or multiple paragraphs are shown in full rather than squashed onto one line.

### Fixed

- `arf ipc send` input that produced no R output (e.g. assignments) could vanish from the REPL instead of being echoed, while inputs that produced output were shown reliably (#265).

## [0.4.3] - 2026-07-04

### Fixed

- The help browser (`:help`), tab completion, and object inspection no longer silently overwrite user variables in `.GlobalEnv` (e.g. variables named `db` or `base` were at risk) (#233).
- Support R installations on RHEL and AlmaLinux by checking `/usr/lib64/R/lib/libR.so` and using lazy symbol resolution when loading libR (#232).
- Fixed `.Rprofile` not being loaded after `:restart!` on macOS/Linux when `R_PROFILE_USER` is set to an empty string in the environment. The fix from #226 applied only to Windows; this extends the same behaviour to Unix where R handles profile loading internally (#234).
- The help browser (`:help`) no longer leaks raw HTML tags from some Rd documentation, which made pages like `pak::FAQ` unreadable (#244).
- On macOS/Linux, Ctrl+C (SIGINT) delivered during R evaluation could terminate the session instead of cancelling the running computation. Ctrl+C now interrupts the evaluation and returns to the prompt, as on Windows (#245).
- Updated to tree-sitter-r 1.3.0 and adjusted the input validator so unclosed raw strings (e.g. `r"(...`) are still correctly detected as incomplete input rather than being sent to R prematurely (#247).

## [0.4.2] - 2026-06-27

### Fixed

- `.Rprofile` is now loaded correctly after `:restart!` when `R_PROFILE_USER` is set to an empty string in the environment. An empty value is now treated as unset, matching R's own behavior. This restores profile loading in environments where a parent process resets `R_PROFILE_USER` to `""` after the initial startup (#226).

## [0.4.1] - 2026-06-13

### Added

- **Experimental:** Fish-style abbreviations for shell mode (`experimental.shell_abbreviations`). Abbreviations are expanded automatically when you press Space or Enter. Only applies to the shell editor, not the R editor. Example: `"gc" = "git commit"` (#218).

### Fixed

- Bracketed paste sequences sent before the first R prompt (e.g. by the vscode-R extension with `r.bracketedPaste: true`) are no longer visibly echoed to the terminal. The fix disables terminal input echo early in the startup sequence, before reedline's first `read_line()` call, and restores the original terminal mode on exit (#219).

## [0.4.0] - 2026-05-31

### Added

- **Experimental:** `--ipc-bind` and `--ipc-pid-file` options for `--with-ipc` mode, enabling editors and external tools to set a deterministic socket path and track the session PID without parsing `arf ipc list`. Startup fails if the PID file cannot be written, so the caller is guaranteed to own the session or receive an error (#207).

### Changed

- **Experimental/Breaking:** `arf headless --bind` renamed to `--ipc-bind`, and `--pid-file` renamed to `--ipc-pid-file`, for consistency with the equivalent new options on `--with-ipc` (#207).

### Fixed

- Tab completion no longer times out inside function call arguments (e.g. `str(aaa_` + Tab). R's completer takes significantly longer when inside a function call because it also looks up argument names. The fix raises the completion timeout floor to 1000ms in that context (and for `::` completions), giving sufficient headroom while retaining a safety boundary against hung completions (#204)

## [0.3.4] - 2026-05-21

### Added

- **Experimental:** `;` shortcut to switch to shell mode at an empty R prompt (`experimental.shell_semicolon_shortcut`). One keypress — no `:shell` or Enter required. Similar to Julia REPL shell mode. When the buffer is not empty, `;` inserts a semicolon as usual. Disabled by default. (#192)

### Fixed

- `:help` no longer fails to render documentation for functions whose Rd source contains `%` operators (e.g. `base::solve`). The root cause was passing `as.character(rd)` without `deparse = TRUE`, which left `%` unescaped and caused the Rd parser to treat the rest of the line as a comment, losing closing braces and producing a parse error (#198)
- History menu replacement now works correctly inside auto-matched pairs (e.g. `(`, `[`, `"`): selecting a history entry no longer leaves the closing delimiter behind (#200)

## [0.3.3] - 2026-05-10

### Added

- `arf -f -`: read R script from stdin when `-` is passed as the file argument
- `arf ipc eval` and `arf ipc send`: `code` argument is now optional; when omitted, code is read from stdin (exits with an error if stdin is a TTY)

### Fixed

- (Windows) `crossterm` patch updates for VT input handling in interactive terminals (#175, #181)
  - Clear `ENABLE_VIRTUAL_TERMINAL_INPUT` (`VT_INPUT`) on exit to restore key handling in shells such as nushell running in Windows Terminal
  - Bump patched `crossterm` revision to include a VT input batch-boundary parsing fix

## [0.3.2] - 2026-05-03

### Added

- Shell mode now supports path completion (#170)

### Fixed

- (Windows) Set `.Platform$GUI` to `"arf-console"` to avoid Rgui-only code paths that can break behavior under arf (#169)
- **Experimental:** Ensure `ARF_IPC_SESSIONS_DIR` override is consistently honored in headless/IPC paths across platforms (#173)

## [0.3.1] - 2026-04-26

### Added

- Document Scoop installation method in README for Windows users (#161)

### Fixed

- (Windows) `.First()` and `.First.sys()` are now called after `.Rprofile` is sourced, matching R's standard startup sequence. Previously these hooks were skipped, causing vscode-R session watcher connections to fail and user-defined startup logic in `.First()` to be ignored (#159)
- (Windows) Restore the parent shell's original console input mode when `arf` exits, preventing shells such as nushell in Windows Terminal from losing `Backspace` and `Enter` after quitting (#162)

## [0.3.0] - 2026-04-16

### Removed

- **Breaking:** Positional script argument (`arf file.R`) has been removed. Use `-f`/`--file` instead: `arf -f file.R` (#151)

### Fixed

- **Experimental:** Place IPC Unix socket in `$XDG_RUNTIME_DIR/arf/` instead of `~/.cache/arf/sessions/`, which is the correct XDG location for runtime sockets. Falls back to a randomized temporary directory when `XDG_RUNTIME_DIR` is not set (e.g. macOS). The socket directory is now validated for safe ownership and permissions (#145)
- Nested list autocomplete (e.g. `l$a$`) no longer returns "NO RECORDS FOUND" — structural operators (`$`, `@`, `[`, `:`) now correctly trigger a fresh completion fetch instead of filtering the previous cache (#150)

## [0.2.7] - 2026-04-02

### Fixed

- Handle Ctrl+C during R evaluation instead of crashing (#143)

## [0.2.6] - 2026-03-29

### Added

- **Experimental:** Headless mode (`arf headless`) for running R without the interactive REPL, controlled entirely via JSON-RPC IPC. Designed for AI agents and CI environments where a terminal is not available (#119, #122, #123, #124, #125, #126)
  - `--bind`, `--pid-file`, `--quiet`, `--log-file` options and graceful shutdown on SIGTERM/SIGHUP
  - `--json` flag to output session info as JSON on startup, enabling programmatic discovery of socket path and session details (#130)
  - Persists evaluated commands to history database with session-scoped isolation via unique session IDs (#133, #134)
- **Experimental:** IPC `history` method and `arf ipc history` CLI subcommand for querying R command history from external tools (#136)
- **Experimental:** IPC session info (`arf ipc session`, `arf ipc list`) and session file now include `log_file` field, exposing the headless mode log file path for debugging and monitoring

### Changed

- **Experimental/Breaking:** All `arf ipc` subcommands now output JSON to stdout (pretty-printed on terminal, compact when piped) (#137)
  - Commands that previously used plain text (`list`, `eval`, `send`, `shutdown`) now return structured JSON
  - Errors are written to stderr as JSON objects of the form `{"error": {"code": "...", "message": "...", "hint": ..., "data": ...}}` with all fields always present (null when not applicable) for a fixed schema
  - Exit codes now indicate error category: 2 (transport), 3 (session), 4 (protocol)
- **Experimental/Breaking:** `arf ipc eval` no longer exits with code 1 for R evaluation errors. R errors are returned as part of the JSON response (exit 0) to distinguish from IPC failures. The `value` and `error` fields are always present (null when not applicable)

### Removed

- **Experimental/Breaking:** Remove the `arf ipc status` subcommand, which is superseded by `arf ipc session` (returns a superset of the same information via IPC)
- **Experimental:** Remove `send` as a JSON-RPC method alias for `user_input`. The CLI subcommand `arf ipc send` is unchanged

## [0.2.5] - 2026-03-19

### Added

- **Experimental:** JSON-RPC IPC server for external tool integration (`--with-ipc`). Supports `evaluate` (silent/visible), `user_input`, and `send` methods over Unix domain sockets (Linux/macOS) or named pipes (Windows). Includes mutual exclusion with console input, alternate mode rejection, and session file discovery. (#113)
- **Experimental:** `:ipc` meta command to start/stop/check IPC server status at runtime (#113)
- Accept all R-compatible CLI flags (`--slave`, `--no-echo`, `--no-save`, `--no-restore`, etc.) so arf can be used as a drop-in `R` replacement in scripts (#109, #111)

### Fixed

- **Windows:** Switch `CharacterMode` from `RGui` to `LinkDLL` to prevent `system()` calls from hanging (#117)

## [0.2.4] - 2026-03-03

### Added

- Matching bracket highlighting: when cursor is on or after a bracket (`()`, `[]`, `{}`), both brackets are highlighted with a background color. Syntax-aware via tree-sitter (skips brackets in strings/comments). Configurable via `[editor] highlight_matching_bracket` (default: `false`) and `[colors.r] matching_bracket` (default: `"LightYellow"`) (#106)
- R's `options(width)` is now synced with the terminal width at startup and dynamically on resize, configurable via `[r] auto_width` (default: `true`) (#104)
- `:changelog` meta command to view the arf changelog in the built-in Markdown pager
- `ARF_HISTORY_DIR` environment variable to override the history directory (priority: CLI `--history-dir` > `ARF_HISTORY_DIR` > TOML `[history] dir` > XDG default)
- Experimental fuzzy matching for `pkg::func` namespace patterns and `library()`/`require()` package name completions (`experimental.r_completion.fuzzy`)
- Configurable `package_functions` for custom function names that trigger package completion (e.g., `box::use`)
- `:restart!` and `:switch!` commands to skip confirmation prompt

### Changed

- Config file parse errors are now reported on startup instead of silently falling back to defaults. `:info` shows the error type, and `arf config check` subcommand provides detailed validation with line/column info (#91)

## [0.2.3] - 2026-02-27

### Added

- Help pages are now rendered as styled Markdown with syntax-highlighted R code blocks (#83)
- Help browser: vignettes and demos listed in search results can now be opened when selected (#80)

### Fixed

- **Windows:** Fixed child process not being waited on during restart, which could cause orphaned processes (#84)
- `R_LIBS_SITE` is no longer incorrectly overridden, fixing site-library discovery on Scoop-installed R (Windows) (#86)

## [0.2.2] - 2026-02-11

### Fixed

- **Unix:** Password prompt (askpass) no longer echoes plaintext input (#78)
- Duration display is now properly cleared after meta command execution (#75)

## [0.2.1] - 2026-02-07

### Added

- `:cd`, `:pushd`, `:popd` meta commands for directory navigation (#60)
  - Path autocompletion with fuzzy matching for `:cd` and `:pushd` arguments
  - In shell mode and `:system`, `cd`/`pushd`/`popd` show a hint suggesting the meta command alternative
- Experimental `{duration}` prompt placeholder for showing command execution time (#75)
  - Format follows starship convention: "5s", "1m30s", "2h48m30s"
  - Configurable format via `experimental.prompt_duration.format` (default: `"{value} "`)
  - Configurable threshold via `experimental.prompt_duration.threshold_ms` (default: 2000ms)
  - Color via `colors.prompt.duration` (default: Yellow)

### Fixed

- Windows: `~` now correctly resolves to the Documents folder instead of USERPROFILE, fixing `R_LIBS_USER` paths when the Documents folder has been moved to a different drive (#68)

## [0.2.0] - 2026-02-06

### Added

- Experimental history browser for interactive history management with search, filtering, copy, and delete support (#38)
  - Column headers, exit code column, and working directory column (#47)
  - Minimum terminal size warning for pager browsers (#50)
- Experimental `arf history import` subcommand for importing history from radian, R, or another arf database (#31)
- Experimental `arf history export` subcommand for backing up history to a unified SQLite file (#54)
  - Exports both R and shell history to a single file with customizable table names
  - Use with `arf history import --from arf` to restore or transfer history
- `editor.auto_suggestions` now supports `"cwd"` mode for directory-aware suggestions (#55)
  - When set to `"cwd"`, suggestions are filtered to history entries recorded in the current directory
  - Falls back to all history if no matches found
- Enhanced `:info` meta command with pager view, clipboard copy, and path masking (#29)
- Vi mode indicator support for prompts via `prompt.vi` and `colors.prompt.vi` config (#23)

### Changed

- `arf history import` now skips duplicate entries by default (anti-join on command text and timestamp). Use `--import-duplicates` to import all entries regardless (#52)
- `arf history import --from arf` now supports importing from unified export files (files other than `r.db` or `shell.db`)
  - Use `--r-table` and `--shell-table` to specify custom table names
- History browser now displays timestamps in local time instead of UTC (#53)
- Vi mode prompt indicators now have sensible defaults: `[I]` for insert mode (LightGreen) and `[N]` for normal mode (LightYellow) (#45)
- **BREAKING:** Configuration structure reorganized — the `[reprex]` section has been split into `[startup.mode]` and `[mode.reprex]` for better semantic organization (#27)
- **BREAKING:** `editor.autosuggestion` config key renamed to `editor.auto_suggestions` for naming consistency with `auto_match` (#48)
- **BREAKING:** `completion.function_paren_check_limit` config key renamed to `completion.auto_paren_limit` (#48)
- **BREAKING:** `editor.mode` is now a typed enum accepting only `"emacs"` or `"vi"` (#48)
- Improved JSON Schema for color properties with proper `oneOf` typing (named string, `{ Fixed: N }`, `{ Rgb: [r, g, b] }`) (#48)

#### Migration Guide

If you have a custom configuration file from 0.1.x, apply the following changes:

| 0.1.x key                               | 0.2.0 key                     |
| --------------------------------------- | ----------------------------- |
| `reprex.enabled`                        | `startup.mode.reprex`         |
| `reprex.autoformat`                     | `startup.mode.autoformat`     |
| `reprex.comment`                        | `mode.reprex.comment`         |
| `editor.autosuggestion`                 | `editor.auto_suggestions`     |
| `completion.function_paren_check_limit` | `completion.auto_paren_limit` |
| `editor.mode = "vim"`                   | `editor.mode = "vi"`          |

**Before (0.1.x):**

```toml
[reprex]
enabled = false
comment = "#> "
autoformat = false

[editor]
autosuggestion = true

[completion]
function_paren_check_limit = 50
```

**After (0.2.0):**

```toml
# Initial mode settings (can be toggled at runtime via :reprex, :autoformat)
[startup.mode]
reprex = false
autoformat = false

# Static reprex configuration (not changeable at runtime)
[mode.reprex]
comment = "#> "

[editor]
auto_suggestions = true

[completion]
auto_paren_limit = 50
```

### Fixed

- **Windows:** Enable bracketed paste mode by patching crossterm with VT input + ANSI parser hybrid support ([crossterm#1030](https://github.com/crossterm-rs/crossterm/pull/1030))
- **Windows:** Fixed garbled error message display caused by CRLF line endings in R output (#56)
- **Windows:** Fixed multiline input causing "invalid token" error due to CRLF newlines from reedline (#57)
- Set `R_DOC_DIR`, `R_SHARE_DIR`, and `R_INCLUDE_DIR` from R's shell wrapper script on startup. On distributions where these paths differ from the default `$R_HOME/<component>` (e.g. Fedora, RHEL), `:help` and `utils::hsearch_db()` could fail because `R.home("doc")` returned a non-existent path (#59)
- Flush stdout after print in `r_write_console_ex` to prevent output buffering issues (#44)
- Use display-width-aware truncation for "Copied" feedback message (#41)
- Mouse wheel scroll now moves cursor in history browser (#40)
- Use display-width-aware text utilities for correct CJK character rendering (#39)
- Correct sponge delay semantics in `history_forget` (#37)
- Windows: Manually source `.Rprofile` etc. after R initialization (#20)
- Use intermediate pointer cast for signal handlers (#16)

## [0.1.1] - 2026-01-31

### Added

- Experimental animated prompt spinner with color support (#9)

### Fixed

- Windows: Enable UTF-8 support for non-ASCII input (#6)
- Improve spinner shutdown responsiveness (#11)
- Add explicit property definitions to ColorsConfig schema (#10)

## [0.1.0] - 2026-01-29

Initial release.
