use rlang_driver::{CheckOutput, check_source_text};
use rlang_fmt::format_source;
use rlang_semantic::SymbolKind;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, Write};

struct ServerState {
    docs: HashMap<String, (String, CheckOutput)>,
}

impl ServerState {
    fn new() -> Self {
        Self {
            docs: HashMap::new(),
        }
    }

    fn update_doc(&mut self, uri: &str, text: String) -> Vec<Value> {
        let check = check_source_text(uri, &text);
        let diags: Vec<Value> = check
            .diagnostics
            .diagnostics
            .iter()
            .map(|d| {
                let line = d.span.line.saturating_sub(1);
                let col = d.span.column.saturating_sub(1);
                let len = d.span.end.saturating_sub(d.span.start).max(1);
                let mut msg = d.message.clone();
                if let Some(ref sug) = d.suggestion {
                    msg.push_str("\nSuggested correction: ");
                    msg.push_str(sug);
                }
                json!({
                    "range": {
                        "start": { "line": line, "character": col },
                        "end": { "line": line, "character": col + len }
                    },
                    "severity": 1,
                    "code": d.code,
                    "source": "rlang",
                    "message": msg
                })
            })
            .collect();
        self.docs.insert(uri.to_string(), (text, check));
        diags
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut writer = io::BufWriter::new(stdout.lock());
    let mut state = ServerState::new();

    while let Some(msg) = read_lsp_message(&mut reader) {
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(json!({}));

        match method {
            "initialize" => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "capabilities": {
                            "textDocumentSync": 1,
                            "hoverProvider": true,
                            "completionProvider": { "triggerCharacters": ["."] },
                            "definitionProvider": true,
                            "referencesProvider": true,
                            "renameProvider": true,
                            "documentSymbolProvider": true,
                            "workspaceSymbolProvider": true,
                            "documentFormattingProvider": true
                        },
                        "serverInfo": { "name": "rlang-lsp", "version": "0.1.0-alpha.1" }
                    }
                });
                write_lsp_message(&mut writer, &resp);
            }
            "shutdown" => {
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": null }),
                );
            }
            "exit" => break,
            "textDocument/didOpen" => {
                if let (Some(uri), Some(text)) = (
                    params.pointer("/textDocument/uri").and_then(|v| v.as_str()),
                    params
                        .pointer("/textDocument/text")
                        .and_then(|v| v.as_str()),
                ) {
                    let diags = state.update_doc(uri, text.to_string());
                    publish_diags(&mut writer, uri, diags);
                }
            }
            "textDocument/didChange" => {
                if let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) {
                    if let Some(text) = params
                        .pointer("/contentChanges/0/text")
                        .and_then(|v| v.as_str())
                    {
                        let diags = state.update_doc(uri, text.to_string());
                        publish_diags(&mut writer, uri, diags);
                    }
                }
            }
            "textDocument/hover" => {
                let res = handle_hover(&state, &params);
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                );
            }
            "textDocument/completion" => {
                let res = handle_completion(&state, &params);
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                );
            }
            "textDocument/definition" => {
                let res = handle_definition(&state, &params);
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                );
            }
            "textDocument/references" => {
                let res = handle_references(&state, &params);
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                );
            }
            "textDocument/rename" => {
                let res = handle_rename(&state, &params);
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                );
            }
            "textDocument/documentSymbol" => {
                let res = handle_doc_symbols(&state, &params);
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                );
            }
            "workspace/symbol" => {
                let res = handle_workspace_symbols(&state, &params);
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                );
            }
            "textDocument/formatting" => {
                let res = handle_formatting(&state, &params);
                write_lsp_message(
                    &mut writer,
                    &json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                );
            }
            _ => {
                if let Some(req_id) = id {
                    write_lsp_message(
                        &mut writer,
                        &json!({ "jsonrpc": "2.0", "id": req_id, "result": null }),
                    );
                }
            }
        }
    }
}

fn word_at(text: &str, line0: usize, char0: usize) -> Option<String> {
    let line = text.lines().nth(line0)?;
    let chars: Vec<char> = line.chars().collect();
    if char0 > chars.len() {
        return None;
    }
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut start = char0.min(chars.len());
    while start > 0 && is_id(chars[start - 1]) {
        start -= 1;
    }
    let mut end = char0.min(chars.len());
    while end < chars.len() && is_id(chars[end]) {
        end += 1;
    }
    if start < end {
        Some(chars[start..end].iter().collect())
    } else {
        None
    }
}

fn handle_hover(state: &ServerState, params: &Value) -> Value {
    let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
        return Value::Null;
    };
    let line = params
        .pointer("/position/line")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let ch = params
        .pointer("/position/character")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let Some((text, out)) = state.docs.get(uri) else {
        return Value::Null;
    };
    if let Some(word) = word_at(text, line, ch) {
        if let Some(sym) = out.semantic.symbols.iter().rfind(|s| s.name == word) {
            return json!({
                "contents": {
                    "kind": "markdown",
                    "value": format!("```rlang\n{}: {}\n```", sym.name, sym.ty)
                }
            });
        }
    }
    Value::Null
}

fn handle_completion(state: &ServerState, params: &Value) -> Value {
    let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
        return json!([]);
    };
    let mut items = Vec::new();
    if let Some((_, out)) = state.docs.get(uri) {
        for sym in &out.semantic.symbols {
            let kind = match sym.kind {
                SymbolKind::Function => 3,
                SymbolKind::Class => 7,
                SymbolKind::Interface => 8,
                SymbolKind::Enum => 13,
                SymbolKind::Constant => 21,
                SymbolKind::Module => 9,
                _ => 6,
            };
            items.push(json!({
                "label": sym.name,
                "kind": kind,
                "detail": sym.ty.to_string()
            }));
        }
    }
    for kw in [
        "say",
        "ask",
        "constant",
        "make",
        "return",
        "if",
        "elif",
        "else",
        "while",
        "for",
        "in",
        "repeat",
        "break",
        "continue",
        "class",
        "interface",
        "enum",
        "try",
        "catch",
        "finally",
        "import",
        "from",
        "as",
        "match",
        "case",
        "true",
        "false",
        "nothing",
    ] {
        items.push(json!({ "label": kw, "kind": 14 }));
    }
    json!(items)
}

fn handle_definition(state: &ServerState, params: &Value) -> Value {
    let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
        return Value::Null;
    };
    let line = params
        .pointer("/position/line")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let ch = params
        .pointer("/position/character")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let Some((text, out)) = state.docs.get(uri) else {
        return Value::Null;
    };
    if let Some(word) = word_at(text, line, ch) {
        if let Some(sym) = out
            .semantic
            .symbols
            .iter()
            .find(|s| s.name == word && s.def_span.line > 0)
        {
            let l = sym.def_span.line.saturating_sub(1);
            let c = sym.def_span.column.saturating_sub(1);
            return json!({
                "uri": uri,
                "range": {
                    "start": { "line": l, "character": c },
                    "end": { "line": l, "character": c + word.len() }
                }
            });
        }
    }
    Value::Null
}

fn handle_references(state: &ServerState, params: &Value) -> Value {
    let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
        return json!([]);
    };
    let line = params
        .pointer("/position/line")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let ch = params
        .pointer("/position/character")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let Some((text, out)) = state.docs.get(uri) else {
        return json!([]);
    };
    let Some(word) = word_at(text, line, ch) else {
        return json!([]);
    };
    let locs: Vec<Value> = out
        .semantic
        .references
        .iter()
        .filter(|r| r.name == word && r.span.line > 0)
        .map(|r| {
            let l = r.span.line.saturating_sub(1);
            let c = r.span.column.saturating_sub(1);
            json!({
                "uri": uri,
                "range": {
                    "start": { "line": l, "character": c },
                    "end": { "line": l, "character": c + word.len() }
                }
            })
        })
        .collect();
    json!(locs)
}

fn handle_rename(state: &ServerState, params: &Value) -> Value {
    let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
        return Value::Null;
    };
    let line = params
        .pointer("/position/line")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let ch = params
        .pointer("/position/character")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let new_name = params.get("newName").and_then(|v| v.as_str()).unwrap_or("");
    let Some((text, out)) = state.docs.get(uri) else {
        return Value::Null;
    };
    let Some(word) = word_at(text, line, ch) else {
        return Value::Null;
    };
    let edits: Vec<Value> = out
        .semantic
        .references
        .iter()
        .filter(|r| r.name == word && r.span.line > 0)
        .map(|r| {
            let l = r.span.line.saturating_sub(1);
            let c = r.span.column.saturating_sub(1);
            json!({
                "range": {
                    "start": { "line": l, "character": c },
                    "end": { "line": l, "character": c + word.len() }
                },
                "newText": new_name
            })
        })
        .collect();
    json!({ "changes": { uri: edits } })
}

fn handle_doc_symbols(state: &ServerState, params: &Value) -> Value {
    let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
        return json!([]);
    };
    let Some((_, out)) = state.docs.get(uri) else {
        return json!([]);
    };
    let syms: Vec<Value> = out
        .semantic
        .symbols
        .iter()
        .filter(|s| s.def_span.line > 0)
        .map(|s| {
            let l = s.def_span.line.saturating_sub(1);
            let c = s.def_span.column.saturating_sub(1);
            let kind = match s.kind {
                SymbolKind::Function => 12,
                SymbolKind::Class => 5,
                SymbolKind::Constant => 14,
                _ => 13,
            };
            json!({
                "name": s.name,
                "kind": kind,
                "range": { "start": { "line": l, "character": c }, "end": { "line": l, "character": c + s.name.len() } },
                "selectionRange": { "start": { "line": l, "character": c }, "end": { "line": l, "character": c + s.name.len() } }
            })
        })
        .collect();
    json!(syms)
}

fn handle_workspace_symbols(state: &ServerState, params: &Value) -> Value {
    let query = params
        .get("query")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase();
    let mut syms = Vec::new();
    for (uri, (_, out)) in &state.docs {
        for s in &out.semantic.symbols {
            if s.def_span.line > 0 && s.name.to_lowercase().contains(&query) {
                let l = s.def_span.line.saturating_sub(1);
                let c = s.def_span.column.saturating_sub(1);
                syms.push(json!({
                    "name": s.name,
                    "kind": 12,
                    "location": {
                        "uri": uri,
                        "range": { "start": { "line": l, "character": c }, "end": { "line": l, "character": c + s.name.len() } }
                    }
                }));
            }
        }
    }
    json!(syms)
}

fn handle_formatting(state: &ServerState, params: &Value) -> Value {
    let Some(uri) = params.pointer("/textDocument/uri").and_then(|v| v.as_str()) else {
        return json!([]);
    };
    let Some((text, _)) = state.docs.get(uri) else {
        return json!([]);
    };
    let formatted = format_source(text);
    let line_count = text.lines().count();
    json!([{
        "range": {
            "start": { "line": 0, "character": 0 },
            "end": { "line": line_count + 1, "character": 0 }
        },
        "newText": formatted
    }])
}

fn publish_diags(writer: &mut impl Write, uri: &str, diags: Vec<Value>) {
    write_lsp_message(
        writer,
        &json!({
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {
                "uri": uri,
                "diagnostics": diags
            }
        }),
    );
}

fn read_lsp_message(reader: &mut impl BufRead) -> Option<Value> {
    let mut content_len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
            content_len = rest.trim().parse().unwrap_or(0);
        }
    }
    if content_len == 0 {
        return None;
    }
    let mut buf = vec![0u8; content_len];
    reader.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn write_lsp_message(writer: &mut impl Write, msg: &Value) {
    let body = msg.to_string();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let _ = writer.write_all(header.as_bytes());
    let _ = writer.write_all(body.as_bytes());
    let _ = writer.flush();
}
