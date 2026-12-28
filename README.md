# oxmake

GNU make rewritten in Rust, plus 73 features make doesn't have, including time-travel debugging
and an MCP server for AI tools. Drop-in: existing makefiles run
unchanged, and every extra is opt-in. 

New to dependency graphs? Nine short interactive lessons, in space: https://iladin.github.io/oxmake/
All the features, and an ox ploughing through git's build: https://iladin.github.io/oxmake/field/

    cargo install --git https://github.com/iladin/oxmake

or from a clone:

    cargo build --release          # Linux; built with Rust 1.97; only dependency is libc
    target/release/oxmake -j8

## Compatibility

Target: GNU make 4.4.90 (the development version after 4.4.1). Written from the manual, the test
suite and observed behaviour, not from GNU make's source.

| Check | Result |
|---|---|
| GNU make's own regression suite | 3,936 of 3,944 checks pass (GNU make itself: 3,943) |
| Linux kernel, `tinyconfig` | `vmlinux` byte-identical, clean and incremental |
| Lua | binary byte-identical |
| git, zstd | same build log, line for line |
| Differential fuzzing, serial | 3,000 random makefiles: 16 differ. Causes: `--trace` wording, and a bare `.SECONDARY:`, which can change rebuild order and occasionally rebuilds a stale order-only file GNU make would skip |
| Differential fuzzing, `-j4` | 1,500 random makefiles, no differences in exit codes or files |

The 8 failing checks expect names in GNU make's internal hash order (`rm a.15 a.1`,
`--print-targets`). oxmake lists them in the order they were defined.

Not supported: Guile, and platforms other than Linux.

**Speed:** about the same. Kernel no-op build: 3.1 s with GNU make, 3.4–3.6 s with oxmake.
20,000-target no-op: 66 ms and 56 ms.

## Time travel

    oxmake --record          # build as usual, and remember everything
    oxmake --rewind          # step through that build, forwards or backwards

A recording holds every variable assignment, every decision and its reason, every command with its
output, and the content of each file as it was at that moment. The debugger opens at the first
failure.

    (rewind) output              what the failing recipe printed
    (rewind) last CFLAGS         jump back to where CFLAGS was last set
    (rewind) print CFLAGS        its value at this moment
    (rewind) cat gen.h           a file as it was then, even if it has been rebuilt since
    (rewind) break app           then continue / rcontinue to run either way
    (rewind) compare 12          what changed since build 12
    (rewind) restore /tmp/then   write all files, as of this moment, into a new directory

`help` lists the rest. `--rewind=N` opens an older build. Recordings live in `.oxmake-rec` (private,
git-ignored, last 10 kept). They contain file contents and makefile variables, so treat them like source.

## AI tools

**MCP server.** `oxmake --mcp` lets an AI tool query and run the build over the Model Context Protocol
(2026-07-28, and older clients back to 2024-11-05). For Claude Code:

    claude mcp add --transport stdio oxmake -- oxmake -C /path/to/project --mcp

Tools: `list_targets`, `explain`, `dependency_tree`, `why`, `affected`, `variables`, `lint`, `build` and
`rewind`. `--mcp=readonly` removes `build`. Reading a makefile runs its `$(shell)` calls either way, so
only point it at makefiles you'd run yourself.

**Failure briefs.** `oxmake --diagnose='claude -p'` writes up a failed build (the command, its output, the
source lines it names, and what changed since the last build that worked) and pipes it to any command.
Set `OXMAKE_AI` to choose one for good; with neither, the brief is printed. Values of variables named
like secrets are blanked first, which is a safety net and not a guarantee. oxmake itself contacts nothing.

## The other 70 extras

### Rebuild less

| Use | Does |
|---|---|
| `.CONTENT_HASH:` or `--content-hash` | A touched but unchanged file doesn't trigger a rebuild, and a rebuild whose output is unchanged stops there |
| `.TRACK_RECIPES:` or `--track-recipes` | Changing `CFLAGS` rebuilds what uses it |
| `.CACHE: %.o` or `--cache[=DIR]` | Restores outputs built before from the same inputs and recipe |
| `%.o: .DEPFILE = $*.d` | Reads compiler-written dependencies; a deleted header causes a rebuild, not an error |
| `%.o: .CACHE_KEY = $(shell cc --version)` | Adds anything you like to the cache key |
| `.CACHE_ROOTS = $(CURDIR)` | Leaves these directories out of the cache key, so checkouts at different paths share entries |
| `--cache-stats`, `--cache-prune=30d` or `=5G` | Shows or trims the cache, least recently used first |
| `--changed[=REF]` | Builds only targets affected by git changes since `REF` |
| `--only app` | Runs just that recipe, ignoring its prerequisites |

### Control recipes

| Use | Does |
|---|---|
| `.MKDIRS:` | Creates each target's directory first |
| `t: .TIMEOUT = 5m` or `--timeout=5m` | Kills a stuck recipe and its children |
| `t: .RETRIES = 2` or `--retries=2` | Retries a flaky recipe line, with backoff |
| `.POOL.link = 1` and `app: .POOL = link` | Caps how many of one kind of job run at once |
| `t: .CONFIRM = Deploy to production?` | Asks first; `--yes` answers for scripts |
| `t: .WORKDIR = sub` | Runs the recipe in another directory |
| `t: .MEMORY = 2G` | Caps memory per process |
| `t: .NICE = 10` | Lowers priority |
| `t: .LOCK = device` | One at a time, across separate builds on this machine |
| `t: .PASS_ENV = PATH HOME` | Hides the rest of the inherited environment |
| `t: .ON_FAIL = ./collect-logs.sh` | Runs after a failure |
| `.CHECK_OUTPUTS:` | Fails a recipe that didn't create its target |
| `.QUIET_OK:` or `--quiet-ok` | Shows output only when a recipe fails |
| `.NEEDS: cmake>=3.20 python3` | Lists every missing tool before starting |

### Schedule

| Use | Does |
|---|---|
| `-jauto` | One job per available processor |
| `--slow-first` | Starts the longest chains first, using past timings |
| `--fail-fast` | Kills running recipes when one fails |
| `--deadline=10m` | Stops the whole build |
| `--max-mem=85` | Starts nothing new while memory is above 85% |

### Write makefiles

| Use | Does |
|---|---|
| `dotenv .env` (`-dotenv` if optional) | Loads and exports KEY=VALUE lines; the real environment wins |
| `$(math 2**10 + 1)` `$(upper)` `$(lower)` `$(reverse)` `$(uniq)` `$(seq 1,9)` `$(sha256)` `$(hashfile)` | Functions you'd otherwise shell out for |
| `$(rglob src/**/*.c)` | Recursive wildcard, sorted |
| `$(relpath a/b,c)` | Path of one file relative to a directory |
| `$(json package.json,version)` | Reads a value from a JSON file |
| `$(getenv HOST,localhost)` | The real environment's value, or a default |
| `$(git-info sha)` | Also `short`, `branch`, `tag`, `describe`, `dirty`, `root` |
| `$(semver $(V) >= 1.9)` | Compares versions |
| `$(find-program clang gcc)` | First one installed |
| `$(now %Y-%m-%d)` | UTC date; honours `SOURCE_DATE_EPOCH` |
| `$(shquote text)` | Quotes for the shell |
| `$(splitby :,a:b)` `$(joinwith -,a b)` | Splits and joins on any text |
| `.oxmakerc` | Default options for a project; `OXMAKE_NO_RC=1` skips it |
| `--init` | Writes a starter Makefile for C, C++, Rust, Go, Node or Python |

### Understand a build

| Use | Does |
|---|---|
| `--explain` | Says why each target is stale; runs nothing |
| `--graph[=dot\|mermaid\|json]` | Prints the dependency graph |
| `--list` | Self-documenting help from `## text` comments, grouped by `##@ Heading` |
| `--profile[=FILE]` | Critical path and slowest targets, plus a Chrome/Perfetto trace |
| `--progress` | `[12/80] target` counter |
| `--log-dir=DIR` | One log per target, and a list of failures at the end |
| `--explain=json` | The same, for programs |
| `--why=FILE` | The path from your goal to a file |
| `--tree[=DEPTH]` | Prerequisites as a tree |
| `--vars[=PATTERN]` | Variables, and where each was set |
| `--trace-var=NAME` | Reports every assignment to a variable |
| `--expand='$(SRC:.c=.o)'` | Expands an expression |
| `--stats` | Size, depth and width of the graph |
| `--html[=FILE]` | Build timeline as a web page |
| `--prefix-output` | Starts each output line with its target |
| `--summary` | One line at the end: built, up to date, failed, time |
| misspelt goals | Suggests the closest target, in a terminal |

### Tooling

| Use | Does |
|---|---|
| `--compile-commands[=FILE]` | Writes `compile_commands.json` for clangd |
| `--affected=FILE,...` | Lists targets that depend on the files; `git diff --name-only \| oxmake --affected=-` |
| `--lint` | Undefined variables, missing `.PHONY`, dead prerequisites, cycles, bare `make`, lost `cd` |
| `--watch` | Rebuilds when a source changes |
| `--junit=FILE` | JUnit XML for CI |
| `--events=FILE` | One JSON object per finished target |
| `--github` | Annotates errors on GitHub pull requests |
| `--notify[=CMD]` | Desktop note, or your command, when done |
| `--completions=bash` | Also `zsh` and `fish` |
| `--bench[=N]` | Times N full builds |
| `--repro-check` | Builds twice and compares every output |
| `--clean` | Deletes what the makefile makes; never sources, git-tracked files or anything outside the directory |

Example:

```make
.CONTENT_HASH:
.TRACK_RECIPES:
.MKDIRS:
.POOL.link = 1

app: .POOL = link
app: build/main.o build/util.o ## Build the program
	$(CC) -o $@ $^

build/%.o: .DEPFILE = build/$*.d
build/%.o: src/%.c
	$(CC) $(CFLAGS) -MMD -MF build/$*.d -c -o $@ $<
```

## Know before you use

- **Cache:** the key covers the target, the expanded recipe and every known prerequisite. It does not
  cover the compiler version or the environment; add those with `.CACHE_KEY`. Give C targets a `.DEPFILE`, or a header change can
  be missed. It only shrinks when you run `--cache-prune`; default location is `~/.cache/oxmake`.
- **`.CACHE_ROOTS`** replaces each listed directory with a marker wherever it starts a path in a target or
  prerequisite name, the expanded recipe, `.CACHE_KEY` or a `.DEPFILE`, then hashes the result. List only
  directories whose path doesn't end up in the outputs: debug info, `__FILE__`, rpaths and generated scripts
  often record it, and a cached copy would carry the first checkout's path.
- **`.TRACK_RECIPES`** expands recipes to compare them, so a `$(shell)` in a recipe also runs on no-op
  builds. Recipes that use `$(eval)`, `$(file)` or `$(info)` are compared unexpanded.
- **State** for content hashes, recipes and timings is kept in `.oxmake.state`. Safe to delete; add it to `.gitignore`.
- **`--log-dir`, `--record`, `--junit`, `--events`, `--html`, `--github`, `--prefix-output` and `.QUIET_OK`** hold a
  recipe's output until it finishes, and merge its stderr into stdout to keep the order.
- **`--deadline`, `--fail-fast` and `.TIMEOUT`** put recipes in their own process group, so they can't read
  from the terminal.
- **Abbreviated options** (`--dry` for `--dry-run`) work for GNU make's options only.
- **Analysis modes** see one make process, not recursive sub-makes.
- Using any extra ties a makefile to oxmake. To guard: `ifneq ($(filter oxmake,$(.FEATURES)),)`.

## Tests

    cargo test --release                                  # unit tests and one or more per feature
    tests/compat.sh                                       # GNU make's suite; run as non-root
    python3 tests/fuzz.py /path/to/make-4.4 target/release/oxmake 1000

## Layout

`parse` reads makefiles, `expand` and `vars` handle variables and functions, `rules` finds implicit
rules, `remake` decides what is stale, `job` runs recipes and the jobserver, `ext/` holds the extras (`record` and `rewind` for time travel, `mcp`, `diagnose`).

`site/` is the project page (`npm install && npm test && npm run build`, then publish `dist/` to `gh-pages`).

MIT licensed.
