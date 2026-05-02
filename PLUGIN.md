Plugin API

- Place executable files in `~/.driveshell/plugins`.
- The plugin name is the file stem (e.g., `echo.sh` or `echo.bat` -> `echo`).
- When you type the plugin name in driveshell, it is executed with arguments passed through.
- Plugins run as child processes and inherit stdin/stdout/stderr from the shell.

Environment variables available to plugins:

- `DRIVESHELL_CWD`: current working directory when the plugin was invoked
- `DRIVESHELL_USER`: the current user name
- `DRIVESHELL_PROMPT`: the raw prompt string from `~/.driveshellrc`
- `DRIVESHELL_PLUGIN`: the plugin name that was invoked

Example: an `echo` plugin that prints its arguments.

Security note: plugins are arbitrary executables — only install trusted scripts.
