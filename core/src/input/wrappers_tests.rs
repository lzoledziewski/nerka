//! A source wrapping others answers every [`LogSource`] method itself, or
//! says why the trait's default is right for it (review 2026-11-28 R6:
//! methods added to the trait were left to their defaults in the
//! wrappers, and answered wrongly there). A method added to the trait
//! fails this test until each wrapper forwards it or is listed here.

/// The trait's methods, from its source.
fn trait_methods() -> Vec<String> {
    let src = include_str!("mod.rs").replace("\r\n", "\n");
    let body = &src[src.find("pub trait LogSource").expect("the trait")..];
    methods(&body[..body.find("\n}\n").expect("its end")])
}

/// The methods an `impl` block in `src` (from `header` to its closing
/// brace) defines.
fn impl_methods(src: &str, header: &str) -> Vec<String> {
    // A checkout on Windows may have CRLF line ends.
    let src = src.replace("\r\n", "\n");
    let body = &src[src.find(header).unwrap_or_else(|| panic!("{header}"))..];
    methods(&body[..body.find("\n}\n").expect("its end")])
}

fn methods(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(|l| l.strip_prefix("    fn "))
        .map(|l| l[..l.find(['(', '<']).expect("a signature")].to_owned())
        .collect()
}

#[test]
fn every_wrapper_answers_every_method_or_says_why() {
    // Defaults that are right, and why. `line_text` derives from the
    // wrapper's own `line_bytes`; a wrapper over sources that aren't one
    // buffer has no `contiguous` (and so is never asked `line_of_offset`
    // or `line_start`).
    let not_one_buffer = ["contiguous", "line_of_offset", "line_start"];
    let wrappers: [(&str, &str, &str, Vec<&str>); 4] = [
        (
            "Concat",
            include_str!("concat.rs"),
            "impl LogSource for Concat {",
            // Bookmarks are a file's: anchors go through each part's View
            // (`parts`); its rows aren't reordered.
            [&not_one_buffer[..], &["line_text", "reordered", "anchor", "line_holding", "lines_at"]].concat(),
        ),
        (
            "View",
            include_str!("concat.rs"),
            "impl LogSource for View<'_> {",
            // A part of a Concat, made for one scan: the whole's size,
            // format and parts are the Concat's to say.
            vec!["line_text", "size_bytes", "index_memory_bytes", "format", "parts", "reordered", "part_files"],
        ),
        (
            "Merged",
            include_str!("merged.rs"),
            "impl LogSource for Merged {",
            // Its rows are its source's lines in time order: the engine and
            // the views map them through `reordered`, not `parts` or
            // `part_files`.
            [&not_one_buffer[..], &["line_text", "parts", "part_files"]].concat(),
        ),
        (
            "Timed",
            include_str!("timed.rs"),
            "impl LogSource for Timed {",
            // Times on one file: one part. `raw` is the row as shown: a
            // table's time cell moved by an offset is what a search for
            // the time finds (`timed::tests::an_offset_moves_every_time`).
            vec!["parts", "part_files", "raw_bytes"],
        ),
    ];
    let all = trait_methods();
    assert!(all.len() > 25 && all.contains(&"line_holding".to_owned()), "read the trait: {all:?}");
    let mut wrong = Vec::new();
    for (name, src, header, defaults) in wrappers {
        let own = impl_methods(src, header);
        for m in &all {
            let forwards = own.contains(m);
            let listed = defaults.contains(&m.as_str());
            if forwards == listed {
                wrong.push(format!(
                    "{name}::{m}: {}",
                    if forwards {
                        "forwards it, but is listed as left to the default"
                    } else {
                        "left to the trait's default: forward it, or list it here with why"
                    }
                ));
            }
        }
        for d in &defaults {
            assert!(all.iter().any(|m| m == d), "{name}: {d} is no method of LogSource");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
