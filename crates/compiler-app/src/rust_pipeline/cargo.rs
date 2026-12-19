//! Build saved Cargo projects using their own toolchain, dependencies and profile.
use super::*;
use serde_json::Value;

pub fn build(root: &Path, path: &Path, source: &str, token: &Cancellation) -> Result<Compilation> {
    let root = root.canonicalize()?;
    let path = path.canonicalize()?;
    anyhow::ensure!(
        std::fs::read_to_string(&path)? == source,
        "The file changed on disk. Reload or save it before compiling Cargo."
    );
    let mut report = Compilation::default();
    let mut command = Command::new(rust::tool("cargo"));
    command
        .current_dir(&root)
        .args([
            "build",
            "--message-format=json",
            "--color=never",
            "--manifest-path",
        ])
        .arg(root.join("Cargo.toml"));
    report.log = format!("$ {command:?}\n");
    let mut pending = Vec::new();
    let mut artifacts = Vec::new();
    let mut edition = None;
    let mut consume = |line: &[u8]| {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        match value["reason"].as_str() {
            Some("compiler-message") => {
                let matches_file = |file: &str| {
                    // Cargo paths are relative to the workspace root, which may be
                    // above the member package containing the active document.
                    root.ancestors()
                        .any(|dir| dir.join(file).canonicalize().is_ok_and(|file| file == path))
                };
                if let Some(diagnostic) =
                    rust::parse_diagnostic(&value["message"], source, matches_file)
                {
                    report.log.push_str(&diagnostic.rendered);
                    report.log.push('\n');
                    report.diagnostics.push(diagnostic);
                }
            }
            Some("compiler-artifact") => {
                let Some(manifest) = value["manifest_path"].as_str().map(Path::new) else {
                    return;
                };
                if !manifest.starts_with(&root) {
                    return;
                }
                if edition.is_none() && manifest == root.join("Cargo.toml") {
                    edition = value["target"]["edition"].as_str().map(str::to_owned);
                }
                let name = value["target"]["name"].as_str().unwrap_or("Cargo target");
                let files = value["filenames"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("\n");
                let state = if value["fresh"].as_bool() == Some(true) {
                    "Up to date"
                } else {
                    "Compiled"
                };
                let detail = format!("{state} · {}\n{files}", manifest.display());
                report.log.push_str(&format!("{name}: {detail}\n"));
                artifacts.push((name.to_owned(), detail));
            }
            _ => {}
        }
    };
    // Cargo emits JSON records for every dependency. Stream them so a large
    // dependency graph cannot exhaust the subprocess console capture limit.
    let result = native::execute_observed(
        &mut command,
        token,
        Duration::MAX,
        |_, _| {},
        |_| {},
        Some(&mut |bytes| {
            pending.extend_from_slice(bytes);
            if let Some(end) = pending.iter().rposition(|byte| *byte == b'\n') {
                for line in pending[..end].split(|byte| *byte == b'\n') {
                    consume(line);
                }
                pending.drain(..=end);
            }
        }),
    )?;
    if !pending.is_empty() {
        consume(&pending);
    }
    report.log.push_str(&result.stderr);
    let success = result.success();
    report.cargo_success = Some(success);
    let outcome = format!(
        "cargo build · exit {:?}; stopped {:?}",
        result.code, result.stopped
    );
    report.log.push_str(&format!("\n{outcome}\n"));

    if !token.is_cancelled() {
        // Inspect the selected file's unexpanded syntax independently. Cargo's
        // diagnostics and exit status remain authoritative for the whole crate.
        let frontend = (|| -> Result<()> {
            anyhow::ensure!(
                source.len() <= 65_536,
                "selected file exceeds the 64 KiB inspection limit"
            );
            let directory = tempfile::tempdir()?;
            let dir = directory.path();
            std::fs::write(dir.join("program.rs"), source)?;
            lex(dir, source, token, &mut report)?;
            if let Some(ast) = dump(
                dir,
                "ast-tree",
                edition.as_deref().unwrap_or("2024"),
                token,
                &mut report.log,
            )? {
                read_tree(
                    &ast,
                    source,
                    Phase::Parsing,
                    "rustc AST (selected file)",
                    &mut report.trace,
                );
                report.raw.insert(Phase::Parsing, ast);
            }
            Ok(())
        })();
        if let Err(error) = frontend {
            report.log.push_str(&format!(
                "\nSelected-file inspection unavailable: {error:#}\n"
            ));
        }
    }
    build_item(
        &mut report.trace,
        0,
        if success {
            "Cargo build complete"
        } else {
            "Cargo build failed"
        },
        &outcome,
    );
    for (index, (name, detail)) in artifacts.iter().enumerate() {
        build_item(&mut report.trace, index + 1, name, detail);
    }
    report.raw.insert(Phase::Native, report.log.clone());
    for phase in Phase::ALL {
        report.raw.entry(phase).or_insert_with(|| "No artifact was collected for this stage. Cargo builds use the project's configured toolchain and profile; intermediate nightly rustc dumps are currently available for standalone Rust files.".into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_build_resolves_dependencies_and_maps_only_active_module_diagnostics() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("dependency/src")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname='fixture'\nversion='0.1.0'\nedition='2024'\n[dependencies]\ndependency={path='dependency'}\n").unwrap();
        std::fs::write(
            root.join("dependency/Cargo.toml"),
            "[package]\nname='dependency'\nversion='0.1.0'\nedition='2024'\n",
        )
        .unwrap();
        std::fs::write(
            root.join("dependency/src/lib.rs"),
            "pub fn value() -> u32 { 42 }",
        )
        .unwrap();
        std::fs::write(
            root.join("src/main.rs"),
            "mod game;\nfn main() { println!(\"{}\", game::value()); }",
        )
        .unwrap();
        let path = root.join("src/game.rs");
        let source = "pub fn value() -> u32 { dependency::value() }";
        std::fs::write(&path, source).unwrap();
        let report = build(root, &path, source, &Cancellation::default()).unwrap();
        assert!(report.succeeded(), "{}", report.log);
        assert!(
            report
                .diagnostics
                .iter()
                .all(|diagnostic| diagnostic.warning)
        );
        assert!(report.raw[&Phase::Native].contains("fixture"));
        assert!(report.trace.last_in(Phase::Native).is_some());

        let source = "pub fn value() -> u32 { true }";
        std::fs::write(&path, source).unwrap();
        std::fs::write(
            root.join("src/main.rs"),
            "mod game;\nfn main() { let _: u32 = false; }",
        )
        .unwrap();
        let report = build(root, &path, source, &Cancellation::default()).unwrap();
        assert!(!report.succeeded());
        let errors: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|diagnostic| !diagnostic.warning)
            .collect();
        assert_eq!(errors.len(), 2, "{}", report.log);
        assert!(errors.iter().any(|error| {
            error
                .span
                .is_some_and(|span| &source[span.range()] == "true")
        }));
        assert!(
            errors
                .iter()
                .any(|error| error.span.is_none() && error.rendered.contains("src/main.rs"))
        );
    }
}
