use rlang_lexer::tokenize;

/// Formats RLang source code using canonical 4-space indentation and clean spacing.
pub fn format_source(source: &str) -> String {
    // Validate lexing first; if fatal lex error prevents safe token formatting, still normalize lines cleanly.
    let _lex = tokenize(source, 0);
    let mut out = Vec::new();
    let mut prev_blank = false;

    for raw_line in source.lines() {
        let trimmed_end = raw_line.trim_end();
        if trimmed_end.is_empty() {
            if !prev_blank && !out.is_empty() {
                out.push(String::new());
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;

        // Normalize leading tabs to 4 spaces
        let mut indent_spaces = 0usize;
        let mut byte_idx = 0usize;
        for (i, ch) in trimmed_end.char_indices() {
            match ch {
                ' ' => {
                    indent_spaces += 1;
                    byte_idx = i + 1;
                }
                '\t' => {
                    indent_spaces += 4;
                    byte_idx = i + 1;
                }
                _ => {
                    byte_idx = i;
                    break;
                }
            }
        }
        let body = &trimmed_end[byte_idx..];
        let normalized_indent = " ".repeat(indent_spaces);
        let formatted_body = normalize_line_spacing(body);
        out.push(format!("{}{}", normalized_indent, formatted_body));
    }

    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    let mut res = out.join("\n");
    if !res.is_empty() {
        res.push('\n');
    }
    res
}

fn normalize_line_spacing(line: &str) -> String {
    if line.starts_with('#') {
        return line.to_string();
    }
    // Preserve strings and clean excess spaces outside strings
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    let mut in_str = false;
    let mut in_char = false;
    let mut prev_space = false;

    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else if c == '"' {
                in_str = false;
            }
            prev_space = false;
            continue;
        }
        if in_char {
            out.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else if c == '\'' {
                in_char = false;
            }
            prev_space = false;
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                prev_space = false;
                out.push(c);
            }
            '\'' => {
                in_char = true;
                prev_space = false;
                out.push(c);
            }
            '#' => {
                out.push('#');
                out.extend(chars);
                break;
            }
            ' ' | '\t' => {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            }
            ',' => {
                if out.ends_with(' ') {
                    out.pop();
                }
                out.push(',');
                if chars
                    .peek()
                    .is_some_and(|&n| n != ' ' && n != ')' && n != ']')
                {
                    out.push(' ');
                    prev_space = true;
                } else {
                    prev_space = false;
                }
            }
            _ => {
                prev_space = false;
                out.push(c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_indentation_and_trailing_spaces() {
        let src = "if true:   \n\tsay  \"hi\"  \n\n\n";
        let fmt = format_source(src);
        assert_eq!(fmt, "if true:\n    say \"hi\"\n");
    }
}

/// Shared recursive walker. Never follow links or rewrite generated dependencies.
pub fn format_path(path: &std::path::Path, check: bool) -> std::io::Result<bool> {
    use std::fs;
    let meta = fs::symlink_metadata(path)?;
    if meta.is_symlink() {
        return Ok(false);
    }
    if meta.is_dir() {
        let mut dirty = false;
        for entry in fs::read_dir(path)? {
            let child = entry?.path();
            if matches!(
                child.file_name().and_then(|s| s.to_str()),
                Some("build" | "target" | ".git" | "node_modules" | "rlang_packages")
            ) {
                continue;
            }
            dirty |= format_path(&child, check)?;
        }
        return Ok(dirty);
    }
    if !meta.is_file() || !path.extension().is_some_and(|s| s == "rl") {
        return Ok(false);
    }
    let source = fs::read_to_string(path)?;
    let formatted = format_source(&source);
    if source == formatted {
        return Ok(false);
    }
    if check {
        println!("Needs formatting: {}", path.display());
    } else {
        fs::write(path, formatted)?;
        println!("Formatted {}", path.display());
    }
    Ok(true)
}
