# diff-pager

A terminal pager for `git diff` output with a sticky filename header.

```
 src/main.rs  [2/5]  34%
──────────────────────────────────────────────────────────────────────────────
 diff --git a/src/main.rs b/src/main.rs
 index abc..def 100644
 --- a/src/main.rs
 +++ b/src/main.rs
 @@ -1,4 +1,4 @@
  fn main() {
-    println!("hello");
+    println!("world");
  }
```

The top line is always the **current file path**, updated as you scroll. Below it is standard diff output with syntax coloring.

## Usage

```sh
git diff          | diff-pager
git diff HEAD~3   | diff-pager
git diff --cached | diff-pager
```

## Keybindings

`less`-compatible — no relearning required.

| Key | Action |
|-----|--------|
| `Space` / `f` / `PageDown` | Forward one page |
| `b` / `PageUp` | Backward one page |
| `Ctrl-F` | Forward one page |
| `Ctrl-B` | Backward one page |
| `Ctrl-D` | Forward half page |
| `Ctrl-U` | Backward half page |
| `j` / `e` / `↓` / `Enter` | Forward one line |
| `k` / `y` / `↑` | Backward one line |
| `g` / `Home` | Go to top |
| `G` / `End` | Go to bottom |
| `l` / `→` | Scroll right |
| `h` / `←` | Scroll left |
| `n` / `]` | Next file |
| `p` / `[` | Previous file |
| `q` / `Ctrl-C` | Quit |

## Building

### Native (macOS)

```sh
cargo build --release
# binary: target/release/diff-pager
```

### Cross-compilation

First-time setup (install tooling):

```sh
make setup
# installs: cargo-zigbuild, zig, rustup targets for Linux and Windows
```

Then build for any target:

```sh
make linux    # → target/x86_64-unknown-linux-musl/release/diff-pager  (static)
make windows  # → target/x86_64-pc-windows-gnu/release/diff-pager.exe
make all      # all three platforms at once
```

The Linux binary is statically linked (musl) and runs on any distribution without glibc version concerns.

## Platform notes

| Platform | Terminal backend |
|----------|-----------------|
| macOS / Linux | `poll(2)` via crossterm `use-dev-tty` feature |
| Windows | Windows Console API |

On Unix, the pager reads diff content from stdin (the pipe) then opens `/dev/tty` directly for keyboard input, so the two streams never conflict.

## Dependencies

- [ratatui](https://github.com/ratatui-org/ratatui) — TUI rendering
- [crossterm](https://github.com/crossterm-rs/crossterm) — terminal control and keyboard events
