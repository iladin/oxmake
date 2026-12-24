# oxmake

GNU make rewritten in Rust, plus 20 features make doesn't have. Drop-in: existing makefiles run
unchanged, and every extra is opt-in. See it plough through git's build: https://iladin.github.io/oxmake/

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
20,000-target no-op: 80 ms and 70 ms.

## The 20 extras

### Rebuild less

| | Use | Does |
|---|---|---|
| 1 | `.CONTENT_HASH:` or `--content-hash` | A touched but unchanged file doesn't trigger a rebuild, and a rebuild whose output is unchanged stops there |
| 2 | `.TRACK_RECIPES:` or `--track-recipes` | Changing `CFLAGS` rebuilds what uses it |
| 3 | `.CACHE: %.o` or `--cache[=DIR]` | Restores outputs built before from the same inputs and recipe |
| 4 | `%.o: .DEPFILE = $*.d` | Reads compiler-written dependencies; a deleted header causes a rebuild, not an error |

### Control recipes

| | Use | Does |
|---|---|---|
| 5 | `.MKDIRS:` | Creates each target's directory first |
| 6 | `t: .TIMEOUT = 5m` or `--timeout=5m` | Kills a stuck recipe and its children |
| 7 | `t: .RETRIES = 2` or `--retries=2` | Retries a flaky recipe line, with backoff |
| 8 | `.POOL.link = 1` and `app: .POOL = link` | Caps how many of one kind of job run at once |

### Write makefiles

| | Use | Does |
|---|---|---|
| 9 | `dotenv .env` (`-dotenv` if optional) | Loads and exports KEY=VALUE lines; the real environment wins |
| 10 | `$(math 2**10 + 1)` `$(upper)` `$(lower)` `$(reverse)` `$(uniq)` `$(seq 1,9)` `$(sha256)` `$(hashfile)` | Functions you'd otherwise shell out for |

### Understand a build

| | Use | Does |
|---|---|---|
| 11 | `--explain` | Says why each target is stale; runs nothing |
| 12 | `--graph[=dot\|mermaid\|json]` | Prints the dependency graph |
| 13 | `--list` | Self-documenting help from `## text` comments, grouped by `##@ Heading` |
| 14 | `--profile[=FILE]` | Critical path and slowest targets, plus a Chrome/Perfetto trace |
| 15 | `--progress` | `[12/80] target` counter |
| 16 | `--log-dir=DIR` | One log per target, and a list of failures at the end |

### Tooling

| | Use | Does |
|---|---|---|
| 17 | `--compile-commands[=FILE]` | Writes `compile_commands.json` for clangd |
| 18 | `--affected=FILE,...` | Lists targets that depend on the files; `git diff --name-only \| oxmake --affected=-` |
| 19 | `--lint` | Undefined variables, missing `.PHONY`, dead prerequisites, cycles, bare `make`, lost `cd` |
| 20 | `--watch` | Rebuilds when a source changes |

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
  cover the compiler version or the environment. Give C targets a `.DEPFILE`, or a header change can
  be missed. The cache is never pruned; default location is `~/.cache/oxmake`.
- **`.TRACK_RECIPES`** expands recipes to compare them, so a `$(shell)` in a recipe also runs on no-op
  builds. Recipes that use `$(eval)`, `$(file)` or `$(info)` are compared unexpanded.
- **State** for 1 and 2 is kept in `.oxmake.state`. Safe to delete; add it to `.gitignore`.
- **`--log-dir`** merges a recipe's stderr into stdout so the log stays in order.
- **Analysis modes** (12, 14–15, 17–19) see one make process, not recursive sub-makes.
- Using any extra ties a makefile to oxmake. To guard: `ifneq ($(filter oxmake,$(.FEATURES)),)`.

## Tests

    cargo test --release                                  # unit tests and one or more per feature
    tests/compat.sh                                       # GNU make's suite; run as non-root
    python3 tests/fuzz.py /path/to/make-4.4 target/release/oxmake 1000

## Layout

`parse` reads makefiles, `expand` and `vars` handle variables and functions, `rules` finds implicit
rules, `remake` decides what is stale, `job` runs recipes and the jobserver, `ext/` holds the extras.

`site/` is the project page (`npm install && npm run build`, then publish `dist/` to `gh-pages`).

MIT licensed.
