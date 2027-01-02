//! First-party BCCL-1.0. Adapted from STABLE 40d1559, rust/native_menu/src/main.rs.
//! Syntax coloring changes presentation only. Keep the entire original source intact.
use eframe::egui;
use std::sync::Arc;
// Unicode cursor offsets must still point into exactly the same text.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum BlackChpokToken {
    Word,
    String,
    Comment,
    Call,
    Plain,
}

fn blackchpok_token<'a>(input: &'a str, lang: &str) -> (&'a str, BlackChpokToken) {
    let b = input.as_bytes();
    let Some(&first) = b.first() else {
        return ("", BlackChpokToken::Plain);
    };
    let python = matches!(lang, "py" | "python" | "pyw");
    let hashes = python || matches!(lang, "sh" | "bash" | "toml" | "yaml" | "yml" | "ps1");
    if (hashes && first == b'#') || (!hashes && input.starts_with("//")) {
        return (
            &input[..input.find('\n').unwrap_or(input.len())],
            BlackChpokToken::Comment,
        );
    }
    if !hashes && input.starts_with("/*") {
        let end = input[2..].find("*/").map_or(input.len(), |i| i + 4);
        return (&input[..end], BlackChpokToken::Comment);
    }
    let rust = matches!(lang, "rs" | "rust");
    let single = first == b'\''
        && (!rust
            || input[1..]
                .chars()
                .next()
                .is_some_and(|c| c == '\\' || input[1 + c.len_utf8()..].starts_with('\'')));
    if first == b'"' || single || first == 96 {
        let triple = python && b.get(1) == Some(&first) && b.get(2) == Some(&first);
        let n = if triple { 3 } else { 1 };
        let mut escaped = false;
        for (i, c) in input[n..].char_indices() {
            if !triple && first != 96 && c == '\n' {
                return (&input[..n + i], BlackChpokToken::String);
            }
            if escaped {
                escaped = false;
                continue;
            }
            if c == '\\' {
                escaped = true;
                continue;
            }
            if c == first as char && input[n + i..].starts_with(&input[..n]) {
                return (&input[..n + i + n], BlackChpokToken::String);
            }
        }
        return (input, BlackChpokToken::String);
    }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    if input.starts_with(word) {
        let end = input.find(|c| !word(c)).unwrap_or(input.len());
        let call = input[end..].starts_with('(') || input[end..].starts_with("!(");
        return (
            &input[..end],
            if call {
                BlackChpokToken::Call
            } else {
                BlackChpokToken::Word
            },
        );
    }
    if input.starts_with(char::is_whitespace) {
        return (
            &input[..input
                .find(|c: char| !c.is_whitespace())
                .unwrap_or(input.len())],
            BlackChpokToken::Plain,
        );
    }
    (
        &input[..input.chars().next().unwrap().len_utf8()],
        BlackChpokToken::Plain,
    )
}

#[test]
fn blackchpok_tokens_preserve_unicode_comments_escapes_and_lifetimes() {
    for (lang, source) in [
        (
            "rs",
            "fn café<'a>(s: &'a str){println!(\"// 🦀\");} // тест\r\n",
        ),
        ("py", "print(\"a\\\"#x\") # note\nn = 4 // 2\n"),
        ("rs", "/* тест */ let msg = \"🧩\";"),
        ("py", "\"\"\"multi\n# text\"\"\"\n"),
    ] {
        let mut remaining = source;
        let mut rebuilt = String::new();
        while !remaining.is_empty() {
            let (piece, _) = blackchpok_token(remaining, lang);
            assert!(!piece.is_empty());
            rebuilt.push_str(piece);
            remaining = &remaining[piece.len()..];
        }
        assert_eq!(rebuilt, source);
    }
    assert_eq!(
        blackchpok_token("println!(x)", "rs"),
        ("println", BlackChpokToken::Call)
    );
    assert_eq!(
        blackchpok_token("'a str", "rs"),
        ("'", BlackChpokToken::Plain)
    );
    assert_eq!(blackchpok_token("// 2", "py").1, BlackChpokToken::Plain);
    assert_eq!(
        blackchpok_token("# тест\nx", "py"),
        ("# тест", BlackChpokToken::Comment)
    );
    assert_eq!(
        blackchpok_token("\"x\\\"y\" // z", "rs"),
        ("\"x\\\"y\"", BlackChpokToken::String)
    );
}

pub(super) fn blackchpok_highlight(
    ui: &egui::Ui,
    text: &dyn egui::TextBuffer,
    width: f32,
    size: f32,
    lang: &str,
) -> Arc<egui::Galley> {
    let dark = ui.visuals().dark_mode;
    let key = (
        text.as_str(),
        lang,
        size.to_bits(),
        dark,
        ui.visuals().text_color(),
        if dark {
            egui::Color32::from_rgb(101, 231, 172)
        } else {
            egui::Color32::from_rgb(154, 64, 30)
        },
    );
    // Cache token colors only. Wrapping, DPI and font atlas remain egui's responsibility.
    let cached = ui
        .ctx()
        .memory_mut(|m| m.caches.cache::<BlackChpokSyntaxCache>().get(key));
    let mut job = if cached.text == key.0 {
        (*cached).clone()
    } else {
        blackchpok_syntax_job(key)
    };
    job.wrap.max_width = width;
    ui.fonts_mut(|f| f.layout_job(job))
}

type BlackChpokSyntaxKey<'a> = (&'a str, &'a str, u32, bool, egui::Color32, egui::Color32);
type BlackChpokSyntaxCache =
    egui::cache::FrameCache<Arc<egui::text::LayoutJob>, BlackChpokSyntaxComputer>;
#[derive(Default)]
struct BlackChpokSyntaxComputer;
impl egui::cache::ComputerMut<BlackChpokSyntaxKey<'_>, Arc<egui::text::LayoutJob>>
    for BlackChpokSyntaxComputer
{
    fn compute(&mut self, key: BlackChpokSyntaxKey<'_>) -> Arc<egui::text::LayoutJob> {
        Arc::new(blackchpok_syntax_job(key))
    }
}
fn blackchpok_syntax_job(
    (source, lang, size, dark, base, accent): BlackChpokSyntaxKey<'_>,
) -> egui::text::LayoutJob {
    let size = f32::from_bits(size);
    let mut job = egui::text::LayoutJob::default();
    let mut remaining = source;
    let mut start = 0;
    let mut previous = base;
    let mut offset = 0;
    let lang = lang.to_ascii_lowercase();
    let rgb = egui::Color32::from_rgb;
    while !remaining.is_empty() {
        let (word, kind) = blackchpok_token(remaining, &lang);
        let color = match word {
            _ if kind == BlackChpokToken::String => {
                if dark {
                    rgb(163, 222, 162)
                } else {
                    rgb(31, 112, 60)
                }
            }
            _ if kind == BlackChpokToken::Comment => {
                if dark {
                    rgb(144, 163, 184)
                } else {
                    rgb(90, 103, 109)
                }
            }
            "enum" | "mod" | "trait" | "where" | "as" | "loop" | "break" | "continue" | "move"
            | "ref" | "crate" | "super" | "static" | "unsafe" | "extern" | "raise" | "with"
            | "yield" | "pass" | "lambda" | "and" | "or" | "not" | "pub" | "fn" | "struct"
            | "impl" | "let" | "mut" | "use" | "def" | "from" | "import" | "class" | "return"
            | "for" | "in" | "while" | "if" | "else" | "elif" | "try" | "except" | "match"
            | "async" | "await" | "const" | "function" | "var" => accent,
            "true" | "false" | "True" | "False" | "None" | "null" | "self" | "Self" | "String"
            | "str" | "int" | "bool" => {
                if dark {
                    egui::Color32::from_rgb(185, 173, 250)
                } else {
                    egui::Color32::from_rgb(124, 92, 191)
                }
            }
            _ if word.starts_with(|c: char| c.is_ascii_digit()) => {
                if dark {
                    egui::Color32::from_rgb(255, 193, 122)
                } else {
                    egui::Color32::from_rgb(160, 73, 21)
                }
            }
            _ if kind == BlackChpokToken::Call => {
                if dark {
                    rgb(125, 187, 255)
                } else {
                    rgb(22, 91, 161)
                }
            }
            _ => base,
        };
        if color != previous {
            if offset > start {
                job.append(
                    &source[start..offset],
                    0.,
                    egui::TextFormat::simple(egui::FontId::monospace(size), previous),
                );
            }
            start = offset;
            previous = color;
        }
        offset += word.len();
        remaining = &remaining[word.len()..];
    }
    if start < offset {
        job.append(
            &source[start..offset],
            0.,
            egui::TextFormat::simple(egui::FontId::monospace(size), previous),
        );
    }
    job
}

#[test]
fn blackchpok_syntax_cache_reuses_unchanged_consumers() {
    let mut cache = BlackChpokSyntaxCache::default();
    let key = (
        "fn run() {}",
        "rs",
        15f32.to_bits(),
        true,
        egui::Color32::WHITE,
        egui::Color32::GREEN,
    );
    let first = cache.get(key);
    let mut changed = key;
    changed.5 = egui::Color32::YELLOW;
    let next = cache.get(changed);
    assert_ne!(
        first.sections[0].format.color,
        next.sections[0].format.color
    );
    assert!(Arc::ptr_eq(&first, &cache.get(key)));
    changed.0 = "fn next() {}";
    assert_eq!(cache.get(changed).text, changed.0);
}
