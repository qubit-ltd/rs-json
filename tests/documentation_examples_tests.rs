// =============================================================================
//    Copyright (c) 2026 Haixing Hu.
//
//    SPDX-License-Identifier: Apache-2.0
//
//    Licensed under the Apache License, Version 2.0.
// =============================================================================

use std::mem::take;

const DOCUMENTS: &[(&str, &str)] = &[
    ("README.md", include_str!("../README.md")),
    ("README.zh_CN.md", include_str!("../README.zh_CN.md")),
    ("doc/user_guide.md", include_str!("../doc/user_guide.md")),
    ("doc/user_guide.zh_CN.md", include_str!("../doc/user_guide.zh_CN.md")),
    ("doc/json_design.md", include_str!("../doc/json_design.md")),
    ("doc/json_design.zh_CN.md", include_str!("../doc/json_design.zh_CN.md")),
    ("doc/number_contract.md", include_str!("../doc/number_contract.md")),
    (
        "doc/number_contract.zh_CN.md",
        include_str!("../doc/number_contract.zh_CN.md"),
    ),
    (
        "doc/benchmark_baseline.md",
        include_str!("../doc/benchmark_baseline.md"),
    ),
    (
        "doc/benchmark_baseline.zh_CN.md",
        include_str!("../doc/benchmark_baseline.zh_CN.md"),
    ),
];

#[derive(Debug)]
struct RustBlock {
    fence_line: usize,
    ignored: bool,
    body: String,
}

#[derive(Debug)]
struct RustScan {
    blocks: Vec<RustBlock>,
    errors: Vec<String>,
}

#[derive(Debug)]
struct Fence {
    marker: char,
    length: usize,
    line: usize,
    collecting_rust: bool,
    ignored: bool,
    body: String,
}

fn rust_blocks(markdown: &str, document: &str) -> RustScan {
    let mut blocks = Vec::new();
    let mut errors = Vec::new();
    let mut active: Option<Fence> = None;

    for (index, line) in markdown.lines().enumerate() {
        let mut indent_columns = 0;
        let mut content_start = 0;
        for (byte_index, ch) in line.char_indices() {
            match ch {
                ' ' => indent_columns += 1,
                '\t' => indent_columns = (indent_columns / 4 + 1) * 4,
                _ => {
                    content_start = byte_index;
                    break;
                }
            }
            content_start = byte_index + ch.len_utf8();
        }
        let content = &line[content_start..];
        if let Some(fence) = active.as_mut() {
            let marker_length = content.chars().take_while(|ch| *ch == fence.marker).count();
            let trailing = &content[marker_length * fence.marker.len_utf8()..];
            if indent_columns < 4
                && marker_length >= fence.length
                && trailing.chars().all(char::is_whitespace)
            {
                if fence.collecting_rust {
                    blocks.push(RustBlock {
                        fence_line: fence.line,
                        ignored: fence.ignored,
                        body: take(&mut fence.body),
                    });
                }
                active = None;
            } else if fence.collecting_rust {
                fence.body.push_str(line);
                fence.body.push('\n');
            }
        } else {
            if indent_columns >= 4 {
                continue;
            }
            let marker = content.chars().next();
            let Some(marker @ ('`' | '~')) = marker else {
                continue;
            };
            let length = content.chars().take_while(|ch| *ch == marker).count();
            if length < 3 {
                continue;
            }
            let info = &content[marker.len_utf8() * length..];
            let language = info.trim();
            let collecting_rust = language == "rust" || language.starts_with("rust,");
            active = Some(Fence {
                marker,
                length,
                line: index + 1,
                collecting_rust,
                ignored: collecting_rust && language.split(',').any(|part| part == "ignore"),
                body: String::new(),
            });
        }
    }

    if let Some(Fence {
        line: fence_line,
        collecting_rust: true,
        ..
    }) = active
    {
        errors.push(format!(
            "{document}: Rust fence opened at line {fence_line} is not closed"
        ));
    }
    RustScan { blocks, errors }
}

fn hidden_or_local_jcs(lines: &str) -> Option<(&str, usize)> {
    for (index, line) in lines.lines().enumerate() {
        let source = line.trim_start();
        if source == "#" || source.starts_with("# ") {
            return Some(("rustdoc hidden line", index + 1));
        }
        if source.contains("cfg(feature = \"jcs\")") || source.contains("cfg(not(feature = \"jcs\"))") {
            return Some(("consumer-local jcs cfg", index + 1));
        }
    }
    None
}

fn inspect_document(name: &str, markdown: &str) -> Vec<String> {
    let scan = rust_blocks(markdown, name);
    let mut errors = scan.errors;
    for block in scan.blocks {
        if let Some((problem, body_line)) = hidden_or_local_jcs(&block.body) {
            errors.push(format!(
                "{name}: Rust fence at line {} contains {problem} on line {}",
                block.fence_line,
                block.fence_line + body_line
            ));
        }
        let jcs_example = block.body.contains("Jcs") || block.body.contains("jcs");
        if jcs_example && !block.ignored {
            errors.push(format!(
                "{name}: JCS Rust fence at line {} must use rust,ignore",
                block.fence_line
            ));
        }
        if block.ignored && !jcs_example {
            errors.push(format!(
                "{name}: ignored Rust fence at line {} is not a JCS example",
                block.fence_line
            ));
        }
    }
    errors
}

#[test]
fn test_published_markdown_rust_fences_are_copyable_and_jcs_is_explicit() {
    let mut errors = Vec::new();
    for (name, markdown) in DOCUMENTS {
        errors.extend(inspect_document(name, markdown));
        if (name.starts_with("README") || name.contains("user_guide")) && !markdown.contains("--include-ignored") {
            errors.push(format!("{name}: missing explicit ignored JCS doctest command"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn test_markdown_scanner_checks_only_rust_fences_and_recognizes_attributes() {
    let markdown = "# title\n\n```text\n# comment\n```\n\n```rust\n#[derive(Debug)]\nfn main() {}\n```\n";
    assert!(inspect_document("fixture.md", markdown).is_empty());
}

#[test]
fn test_markdown_scanner_ignores_rust_looking_text_inside_longer_fence() {
    let markdown = "````text\n```rust\n# hidden text\nuse qubit_json::Jcs;\n```\n````\n```rust\n# let value = 1;\nuse qubit_json::Jcs;\n```\n";
    let blocks = rust_blocks(markdown, "fixture.md").blocks;
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fence_line, 7);
    assert_eq!(blocks[0].body, "# let value = 1;\nuse qubit_json::Jcs;\n");

    let errors = inspect_document("fixture.md", markdown);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].contains("rustdoc hidden line"), "{errors:?}");
    assert!(errors[1].contains("must use rust,ignore"), "{errors:?}");
}

#[test]
fn test_markdown_scanner_does_not_open_indented_fence_outside_rust() {
    let markdown = "    ````text\n```rust\n# let value = 1;\n```\n";
    let blocks = rust_blocks(markdown, "fixture.md").blocks;
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fence_line, 2);
    assert_eq!(blocks[0].body, "# let value = 1;\n");

    let errors = inspect_document("fixture.md", markdown);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("rustdoc hidden line"), "{errors:?}");
}

#[test]
fn test_markdown_scanner_keeps_indented_fence_marker_inside_rust_body() {
    let markdown = "```rust\n    ````text\n# let value = 1;\n```\n";
    let blocks = rust_blocks(markdown, "fixture.md").blocks;
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].fence_line, 1);
    assert_eq!(blocks[0].body, "    ````text\n# let value = 1;\n");

    let errors = inspect_document("fixture.md", markdown);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("rustdoc hidden line"), "{errors:?}");
}

#[test]
fn test_markdown_scanner_rejects_hidden_lines_and_local_jcs_wrappers() {
    let hidden = "```rust\nfn main() {\n# let x = 1;\n}\n```\n";
    assert!(inspect_document("fixture.md", hidden)[0].contains("line 3"));

    let cfg = "```rust\n#[cfg(feature = \"jcs\")]\nfn main() {}\n```\n";
    assert!(inspect_document("fixture.md", cfg)[0].contains("consumer-local jcs cfg"));
}

#[test]
fn test_markdown_scanner_recognizes_multiple_ignored_rust_fences() {
    let markdown = "```rust,ignore\nuse qubit_json::Jcs;\n```\n```rust\nfn main() {}\n```\n";
    let blocks = rust_blocks(markdown, "fixture.md").blocks;
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].ignored);
    assert!(!blocks[1].ignored);
}

#[test]
fn test_markdown_scanner_rejects_unclosed_fences_and_unignored_jcs_examples() {
    let unclosed = "```rust\nfn main() {}\n";
    assert!(inspect_document("fixture.md", unclosed)[0].contains("not closed"));

    let unignored_jcs = "```rust\nuse qubit_json::decode::JcsDecoder;\n```\n";
    assert!(inspect_document("fixture.md", unignored_jcs)[0].contains("must use rust,ignore"));
}
