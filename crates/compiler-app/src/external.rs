//! Explicit, single-file tools. Merely opening or scanning a file never launches one.
use crate::{
    dialect::Dialect::{self, *},
    native,
};
use anyhow::{Context, Result, bail, ensure};
use compiler_core::trace::Cancellation;
use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

pub(crate) fn tool(name: &str) -> Result<PathBuf> {
    let mut paths =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    paths.extend(
        [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/local/go/bin",
            "/usr/bin",
        ]
        .map(PathBuf::from),
    );
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        paths.extend([
            home.join(".bun/bin"),
            home.join(".dotnet"),
            home.join(".local/bin"),
        ]);
        if matches!(name, "node" | "npm" | "pnpm" | "yarn")
            && let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node"))
        {
            let mut versions: Vec<_> = entries.flatten().map(|e| e.path().join("bin")).collect();
            versions.sort();
            paths.extend(versions.into_iter().rev());
        }
    }
    paths
        .into_iter()
        .filter(|p| p.is_absolute())
        .map(|p| p.join(name))
        .find(|p| p.is_file())
        .with_context(|| format!("Cannot find {name}. Install its toolchain or add it to PATH."))
}

fn checked(cmd: &mut Command, token: &Cancellation) -> Result<String> {
    ensure!(!token.is_cancelled(), "Cancelled");
    let out = native::execute(cmd, token, Duration::from_secs(120), |_, _| {})?;
    ensure!(
        out.success(),
        "{} · {:?} {} {}",
        cmd.get_program().to_string_lossy(),
        out.stopped,
        out.stderr,
        out.stdout
    );
    Ok(if out.stdout.is_empty() {
        out.stderr
    } else {
        out.stdout
    })
}

fn launcher(name: &str, path: &Path) -> Result<Command> {
    let mut cmd = Command::new(tool(name)?);
    cmd.current_dir(path.parent().context("Missing source directory")?);
    Ok(cmd)
}

impl Dialect {
    pub fn artifact(self) -> Option<&'static str> {
        match self {
            C | Cpp | Swift | Go | Zig => Some("Assembly"),
            Python | Ruby | Lua | Java | Kotlin => Some("Bytecode"),
            Js | Ts => Some("V8 bytecode"),
            _ => None,
        }
    }
    pub fn runnable(self, path: &Path) -> bool {
        let name = path.to_string_lossy().to_lowercase();
        ![
            ".h", ".hpp", ".hh", ".hxx", ".ipp", ".pyi", ".d.ts", ".d.mts", ".d.cts", ".csx",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix))
    }
    fn compiler(self, path: &Path, optimized: bool) -> Result<Command> {
        let mut cmd = launcher(
            match self {
                C => "clang",
                Cpp => "clang++",
                Swift => "swiftc",
                Go => "go",
                Zig => "zig",
                _ => bail!("Not a native target"),
            },
            path,
        )?;
        match self {
            C | Cpp => {
                cmd.args(["-g", if optimized { "-O2" } else { "-O0" }]);
                if self == Cpp {
                    cmd.arg("-std=c++20");
                }
            }
            Swift => {
                cmd.args(["-g", if optimized { "-O" } else { "-Onone" }]);
            }
            Go => {
                cmd.arg("build");
                if !optimized {
                    cmd.arg("-gcflags=-N -l");
                }
            }
            Zig => {
                cmd.args([
                    "build-exe",
                    "-O",
                    if optimized { "ReleaseSafe" } else { "Debug" },
                ]);
            }
            _ => unreachable!(),
        }
        Ok(cmd)
    }
    pub fn prepare(
        self,
        path: &Path,
        dir: &Path,
        optimized: bool,
        token: &Cancellation,
    ) -> Result<Command> {
        ensure!(self.runnable(path), "Choose an executable source file");
        let bin = dir.join("program");
        let mut cmd = match self {
            C | Cpp | Swift | Go | Zig => {
                let mut compiler = self.compiler(path, optimized)?;
                if self == Zig {
                    compiler.arg(format!("-femit-bin={}", bin.display()));
                } else {
                    compiler.arg("-o").arg(&bin);
                }
                checked(compiler.arg(path), token)?;
                Command::new(bin)
            }
            Java => {
                checked(
                    launcher("javac", path)?
                        .arg("-g")
                        .arg("-d")
                        .arg(dir)
                        .arg(path),
                    token,
                )?;
                let mut java = launcher("java", path)?;
                java.arg("-cp").arg(dir).arg(java_class(path)?);
                java
            }
            Kotlin => {
                let jar = dir.join("app.jar");
                checked(
                    launcher("kotlinc", path)?
                        .arg(path)
                        .args(["-include-runtime", "-d"])
                        .arg(&jar),
                    token,
                )?;
                let mut java = launcher("java", path)?;
                java.arg("-jar").arg(jar);
                java
            }
            _ => {
                let name = match self {
                    Python => "python3",
                    Js | Ts if path.extension().is_some_and(|e| e == "jsx") => "bun",
                    Js | Ts => "node",
                    Tsx => "bun",
                    Ruby => "ruby",
                    Php => "php",
                    Dart => "dart",
                    Cs => "dotnet",
                    Lua => "lua",
                    _ => unreachable!(),
                };
                let mut runtime = launcher(name, path)?;
                if self == Cs {
                    runtime.args(["run", "--file"]);
                }
                runtime.arg(path);
                runtime
            }
        };
        cmd.current_dir(path.parent().context("No source folder")?);
        Ok(cmd)
    }

    pub fn inspect(self, path: &Path, optimized: bool, token: &Cancellation) -> Result<String> {
        let tmp = tempfile::tempdir()?;
        match self {
            Js | Ts => checked(
                launcher("node", path)?
                    .args([
                        "--experimental-vm-modules",
                        "--no-warnings",
                        "-e",
                        include_str!("../support/v8-bytecode.cjs"),
                    ])
                    .arg(path),
                token,
            ),
            Python => checked(
                launcher("python3", path)?
                    .args(["-I", "-S", "-m", "dis"])
                    .arg(path),
                token,
            ),
            Ruby => checked(launcher("ruby", path)?.arg("--dump=insns").arg(path), token),
            Lua => checked(launcher("luac", path)?.args(["-l", "-p"]).arg(path), token),
            Java | Kotlin => {
                let tool = if self == Java { "javac" } else { "kotlinc" };
                checked(
                    launcher(tool, path)?.arg("-d").arg(tmp.path()).arg(path),
                    token,
                )?;
                let class = if self == Java {
                    java_class(path)?
                } else {
                    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                    let mut chars = stem.chars();
                    format!(
                        "{}{}Kt",
                        chars.next().unwrap_or_default().to_uppercase(),
                        chars.as_str()
                    )
                };
                checked(
                    launcher("javap", path)?
                        .arg("-classpath")
                        .arg(tmp.path())
                        .args(["-c", "-p"])
                        .arg(class),
                    token,
                )
            }
            Go | Zig | C | Cpp | Swift => {
                let mut cmd = self.compiler(path, optimized)?;
                let output = tmp.path().join("program.s");
                match self {
                    Go => {
                        cmd.arg(if optimized {
                            "-gcflags=-S"
                        } else {
                            "-gcflags=-N -l -S"
                        })
                        .arg("-o")
                        .arg(tmp.path().join("program"));
                        return checked(cmd.arg(path), token);
                    }
                    Zig => {
                        cmd.arg("-fno-emit-bin")
                            .arg(format!("-femit-asm={}", output.display()));
                    }
                    _ => {
                        cmd.args(["-S", "-o"]).arg(&output);
                    }
                }
                checked(cmd.arg(path), token)?;
                ensure!(
                    output.metadata()?.len() <= 4 * 1024 * 1024,
                    "Assembly exceeds the 4 MiB display limit"
                );
                Ok(std::fs::read_to_string(output)?)
            }
            _ => bail!("Use the syntax tree for this language"),
        }
    }
}

fn java_class(path: &Path) -> Result<String> {
    let source = std::fs::read_to_string(path)?;
    let tree = Java.parse(&source).map_err(anyhow::Error::msg)?;
    let root = tree.root_node();
    let mut cursor = root.walk();
    let package = root
        .named_children(&mut cursor)
        .find(|n| n.kind() == "package_declaration")
        .and_then(|n| n.named_child(0))
        .map_or(String::new(), |n| format!("{}.", &source[n.byte_range()]));
    Ok(format!(
        "{package}{}",
        path.file_stem().context("No class name")?.to_string_lossy()
    ))
}

#[derive(Clone, Copy)]
pub enum Tone {
    Keyword,
    Literal,
    Comment,
}
pub type Colors = Vec<(std::ops::Range<usize>, Tone)>;
fn color_node(node: tree_sitter::Node<'_>, colors: &mut Colors) {
    if node.child_count() != 0 || node.is_missing() {
        return;
    }
    let tone = match node.kind() {
        k if k.contains("comment") => Some(Tone::Comment),
        k if k.contains("string")
            || k.ends_with("literal")
            || matches!(
                k,
                "integer" | "number" | "float" | "true" | "false" | "null" | "nil" | "None"
            ) =>
        {
            Some(Tone::Literal)
        }
        k if (!node.is_named() && k.chars().next().is_some_and(char::is_alphabetic))
            || matches!(
                k,
                "primitive_type" | "type_identifier" | "builtin_type" | "predefined_type"
            ) =>
        {
            Some(Tone::Keyword)
        }
        _ => None,
    };
    if let Some(tone) = tone {
        colors.push((node.byte_range(), tone));
    }
}

pub fn syntax_colors(d: Dialect, source: &str, token: &Cancellation) -> Result<Colors> {
    let tree = d.parse(source).map_err(anyhow::Error::msg)?;
    let mut colors = Vec::new();
    let mut cursor = tree.walk();
    loop {
        ensure!(!token.is_cancelled(), "Cancelled");
        color_node(cursor.node(), &mut colors);
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(colors);
            }
        }
    }
}
pub fn syntax(
    d: Dialect,
    source: &str,
    token: &Cancellation,
    colors: &mut Colors,
) -> Result<String> {
    use std::fmt::Write;
    let tree = d.parse(source).map_err(anyhow::Error::msg)?;
    let mut output = String::new();
    let mut cursor = tree.walk();
    let mut depth = 0usize;
    loop {
        let node = cursor.node();
        color_node(node, colors);
        if node.is_named() || node.is_missing() {
            let leaf = if node.named_child_count() == 0 {
                source[node.byte_range()]
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(88)
                    .collect::<String>()
            } else {
                String::new()
            };
            writeln!(
                output,
                "{:>5}  {}{}{}  {}",
                node.start_position().row + 1,
                "  ".repeat(depth.min(50)),
                if node.is_missing() { "Missing " } else { "" },
                node.kind(),
                leaf
            )?;
        }
        if output.len() > 1024 * 1024 {
            output.push_str("Tree truncated at 1 MiB");
            break;
        }
        ensure!(!token.is_cancelled(), "Cancelled");
        if cursor.goto_first_child() {
            depth += 1;
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(output);
            }
            depth -= 1;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "local Apple tools, Python, Node, Bun and Ruby"]
    fn live_languages() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let t = Cancellation::default();
        for (lang, ext, source) in [
            (
                C,
                "c",
                "#include <stdio.h>\nint main(void){puts(\"hello\");}",
            ),
            (
                Cpp,
                "cpp",
                "#include <iostream>\nint main(){std::cout<<\"hello\";}",
            ),
            (Swift, "swift", "print(\"hello\")"),
            (
                Python,
                "py",
                "def work():\n    return sum(i*i for i in range(800000))\nwork()\nx=bytearray(80000)\nprint('hello')",
            ),
            (Js, "js", "console.log('hello')"),
            (Ts, "ts", "const s: string='hello';console.log(s)"),
            (Tsx, "tsx", "const s: string='hello';console.log(s)"),
            (Ruby, "rb", "puts 'hello'"),
        ] {
            let path = dir.path().join(format!("main file.{ext}"));
            std::fs::write(&path, source)?;
            let mut cmd = lang.prepare(&path, dir.path(), true, &t)?;
            let r = native::execute(&mut cmd, &t, Duration::from_secs(10), |_, _| {})?;
            ensure!(r.success() && r.stdout.trim() == "hello", "{lang:?}: {r:?}");
            if lang.artifact().is_some() {
                let code = lang.inspect(&path, true, &t)?;
                if matches!(lang, Js | Ts) {
                    ensure!(
                        code.contains("Bytecode length"),
                        "V8 did not return bytecode"
                    );
                }
                ensure!(code.len() > 30, "{lang:?} {code}");
            }
            println!("{lang:?} Run + {:?} OK", lang.artifact());
            if matches!(lang, Python | C | Js | Ts) {
                for mode in [crate::profile::Mode::Cpu, crate::profile::Mode::Heap] {
                    let r = crate::profile::capture(
                        mode,
                        true,
                        None,
                        None,
                        Some((lang, &path)),
                        &t,
                        |_, _| {},
                    )?;
                    assert!(!r.metrics.is_empty());
                    if lang == Python {
                        ensure!(
                            r.graph
                                .frames
                                .iter()
                                .any(|f| f.name.contains("main file.py")),
                            "missing Python source frames"
                        );
                        if mode == crate::profile::Mode::Heap {
                            ensure!(
                                r.graph.frames[0].weight >= 80000,
                                "missing Python allocation"
                            );
                        }
                    }
                    println!("{lang:?} {mode:?} {:?}", r.metrics);
                }
            }
        }
        Ok(())
    }
}
