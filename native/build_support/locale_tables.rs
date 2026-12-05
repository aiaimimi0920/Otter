//! Move independent literal labels into one immutable bilingual table. Dynamic Fluent
//! grammar, terms, attributes, references and missing translations stay with Fluent.
use fluent_syntax::{ast, parser, serializer};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

fn sources(language: &str) -> Vec<String> {
    let dir = Path::new("assets/locales").join(language);
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = fs::read_dir(dir)
        .expect("bundled locale directory")
        .map(|entry| entry.expect("locale entry").path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "ftl"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "empty {language} locale");
    files
        .iter()
        .map(|p| fs::read_to_string(p).expect("UTF-8 Fluent catalog"))
        .collect()
}

fn literals(sources: &[String]) -> BTreeMap<&str, &str> {
    // Fluent identifiers use these ASCII characters. A token appearing only at its
    // declaration cannot be referenced by any other entry in this locale. A match
    // in comments or plain text merely leaves the message on the normal Fluent path.
    let mut uses = HashMap::<&str, usize>::new();
    for source in sources {
        for token in source.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_') {
            if !token.is_empty() {
                *uses.entry(token).or_default() += 1;
            }
        }
    }
    let mut found = BTreeMap::new();
    for source in sources {
        let resource = parser::parse_runtime(source.as_str()).expect("valid bundled Fluent file");
        for entry in resource.body {
            if let ast::Entry::Message(m) = entry {
                if m.attributes.is_empty() && uses.get(m.id.name) == Some(&1) {
                    if let Some(value) = m.value {
                        if let [ast::PatternElement::TextElement { value }] = value.elements[..] {
                            found.insert(m.id.name, value);
                        }
                    }
                }
            }
        }
    }
    found
}

fn residual(sources: &[String], packed: &BTreeMap<&str, (&str, &str)>) -> String {
    let mut text = String::new();
    for source in sources {
        let mut resource =
            parser::parse_runtime(source.as_str()).expect("valid bundled Fluent file");
        resource.body.retain(
            |entry| !matches!(entry, ast::Entry::Message(m) if packed.contains_key(m.id.name)),
        );
        text.push_str(&serializer::serialize(&resource));
        text.push('\n');
    }
    text
}

pub fn generate() {
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    let en = sources("en");
    let zh = sources("zh-Hans");
    let chinese = literals(&zh);
    let both: BTreeMap<_, _> = literals(&en)
        .into_iter()
        .filter_map(|(id, english)| Some((id, (english, *chinese.get(id)?))))
        .collect();
    let mut pool = String::new();
    let mut rows = String::from("&[\n");
    for (id, (en, zh)) in &both {
        let key = pool.len();
        pool.push_str(id);
        let a = pool.len();
        pool.push_str(en);
        let b = pool.len();
        pool.push_str(zh);
        writeln!(rows, "[{key},{a},{b}],").unwrap();
    }
    let end = u32::try_from(pool.len()).expect("bundled labels exceed the u32 offset limit");
    writeln!(rows, "[{end},{end},{end}],\n]").unwrap();
    fs::write(out.join("label-offsets.rs"), rows).unwrap();
    fs::write(out.join("label-text.utf8"), pool).unwrap();
    for (language, sources) in [("en", &en), ("zh", &zh)] {
        fs::write(
            out.join(format!("full-{language}.ftl")),
            sources.join("\n\n"),
        )
        .unwrap();
        fs::write(
            out.join(format!("dynamic-{language}.ftl")),
            residual(sources, &both),
        )
        .unwrap();
    }
}
