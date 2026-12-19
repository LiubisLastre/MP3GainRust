//! Comprobación de enlaces relativos de los libros mdBook del manual.

use std::fs;
use std::path::{Path, PathBuf};

/// Verifica que todos los enlaces markdown relativos bajo `root` resuelvan a
/// archivos existentes.
///
/// # Errors
/// Devuelve un resumen con los enlaces rotos encontrados.
pub fn check_manual_links(root: &Path) -> Result<(), String> {
    if !root.is_dir() {
        return Err(format!(
            "directorio del manual no encontrado: {}",
            root.display()
        ));
    }
    let mut markdown_files = Vec::new();
    collect_markdown(root, &mut markdown_files)?;
    markdown_files.sort();
    let mut errors = Vec::new();
    let mut checked = 0usize;
    for file in &markdown_files {
        let text = fs::read_to_string(file)
            .map_err(|error| format!("{}: no se pudo leer: {error}", file.display()))?;
        for link in extract_links(&text) {
            let target = link.split('#').next().unwrap_or("").trim();
            if target.is_empty() || is_external(target) {
                continue;
            }
            let target_path = if let Some(stripped) = target.strip_prefix('/') {
                root.join(stripped)
            } else {
                file.parent().unwrap_or(root).join(target)
            };
            checked += 1;
            if !target_path.exists() {
                errors.push(format!("{}: enlace roto `{link}`", file.display()));
            }
        }
    }
    if errors.is_empty() {
        println!(
            "Manual verificado: {} archivos, {} enlaces relativos",
            markdown_files.len(),
            checked
        );
        Ok(())
    } else {
        Err(format!(
            "{} enlaces rotos:\n{}",
            errors.len(),
            errors.join("\n")
        ))
    }
}

fn collect_markdown(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|error| format!("{}: no se pudo leer: {error}", dir.display()))?;
    for entry in entries.filter_map(std::result::Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            collect_markdown(&path, files)?;
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            files.push(path);
        }
    }
    Ok(())
}

fn extract_links(text: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut rest = text;
    while let Some(index) = rest.find("](") {
        let after = &rest[index + 2..];
        let Some(end) = after.find(')') else {
            break;
        };
        let raw = &after[..end];
        let link = raw
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(['<', '>'])
            .to_string();
        if !link.is_empty() {
            links.push(link);
        }
        rest = &after[end + 1..];
    }
    links
}

fn is_external(target: &str) -> bool {
    let lower = target.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("ftp://")
        || lower.starts_with("//")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_relative_links_and_ignores_external_and_anchors() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(
            dir.path().join("SUMMARY.md"),
            "# Summary\n\n- [Cap](chapter.md)\n",
        )
        .expect("summary");
        fs::write(
            dir.path().join("chapter.md"),
            "Enlace [inicio](SUMMARY.md#summary) y [web](https://example.com).\n",
        )
        .expect("chapter");
        check_manual_links(dir.path()).expect("enlaces válidos");
    }

    #[test]
    fn reports_broken_relative_links() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("SUMMARY.md"), "[Roto](missing.md)\n").expect("summary");
        let error = check_manual_links(dir.path()).expect_err("debe fallar");
        assert!(error.contains("missing.md"), "error: {error}");
        assert!(error.contains("SUMMARY.md"), "error: {error}");
    }
}
