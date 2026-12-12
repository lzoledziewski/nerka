//! `nerka help`: the topics, and the agents' guide.

use super::*;

/// Examples of NFD per kind of file, after the grammar (`nerka help nfd`).
pub(crate) const NFD_EXAMPLES: &str = r#"
Examples
  text      level >= ERROR AND raw ~ /timeout|refused/i
            "disk full" OR /out of memory/        (a string or a regex alone: raw)
  JSON      level >= WARN AND user == "bob"       (a record's keys are fields)
  DLT       apid == NAV AND ctid == MAIN AND level >= WARN
            ecu == ECU1 AND payload ~ /gps (lost|weak)/
  captures  proto == SOMEIP AND type == ERROR     (--someip-port PORT)
  signals   @speed > 100                          (--signal 'speed=/speed=(?<speed>\d+)/')
  time      @time >= "2026-11-07 10:00:01"
  windows   before(30s, level >= ERROR)           around(10s, 2s, /crash/)
  marks     bookmark OR level >= ERROR            (the file's .nerka-marks)

A file's fields: nerka help fields FILE. More: docs/user/queries.md.
"#;

/// `nerka help agent`: how an AI agent (or a person) analyses logs with
/// nerka, in one read (`docs/dev/ai.md`, workflow A).
pub(crate) const AGENT_GUIDE: &str = include_str!("agent_guide.md");

/// `nerka help skill`: the guide as a skill file (`SKILL.md`) for AI
/// clients that read skills.
pub(crate) const SKILL_HEAD: &str = "---
name: nerka
description: Analyse logs and traces (text, JSON Lines, DLT, pcap, pcapng, MF4) with the nerka command line - what a file holds, filters, patterns, comparisons, lifecycles, checks - and leave the findings as bookmarks the user sees in nerka-gui. Use for root-cause analysis of a log or trace.
---

";

/// `nerka help [TOPIC]`: the commands, a command, `nfd`, `agent`, `skill`
/// or `fields FILE…`.
/// The library's queries with their notes, for an agent's guide (owner,
/// 2026-11-25: "available queries with their notes is where the knowledge
/// is"): a section after the guide, empty without packs.
pub(crate) fn library_for_agents(run: &Run, packs: &[PathBuf]) -> String {
    let lib = match library(run, packs) {
        Ok(lib) => lib,
        // Said, not left out silently.
        Err(e) => return format!("\n## The user's query library\n\nIt couldn't be read: {e:#}\n"),
    };
    let mut out = String::new();
    for p in lib.packs() {
        for q in &p.queries {
            let params = if q.params.is_empty() { String::new() } else { format!("({})", q.params.join(", ")) };
            let labels = if q.labels.is_empty() { String::new() } else { format!(" [{}]", q.labels.join(", ")) };
            let note = q.note.trim().replace('\n', " ");
            let note = if note.is_empty() { String::new() } else { format!(": {note}") };
            out +=
                &format!("- `{}.{}{params}`{labels}{note}\n  `{}`\n", p.name, q.id, q.text.trim().replace('\n', " "));
        }
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "\n## The user's query library\n\nQueries saved in the user's packs, each with its note: what they \
         know about these logs. Pick one by name (`nerka --pack DIR search --pick pack.query FILE`, `-p NAME=VALUE` \
         for a parameter) or use its NFD. Propose new or better ones to the user; don't edit their packs.\n\n{out}"
    )
}

pub(crate) fn help(run: &Run, topic: &[String], packs: &[PathBuf], out: &mut impl Write) -> Result<()> {
    let mut cmd = Cli::command();
    // Subcommands' usage says `nerka filter`, not `filter`.
    cmd.build();
    match topic {
        [] => write!(out, "{}", cmd.render_long_help())?,
        [t] if t.eq_ignore_ascii_case("agent") => {
            write!(out, "{AGENT_GUIDE}{}{}", library_for_agents(run, packs), saved_for_agents(run))?
        }
        [t] if t.eq_ignore_ascii_case("skill") => {
            write!(out, "{SKILL_HEAD}{AGENT_GUIDE}{}{}", library_for_agents(run, packs), saved_for_agents(run))?
        }
        [t] if t.eq_ignore_ascii_case("nfd") => {
            writeln!(out, "NFD, the query language of nerka:\n")?;
            write!(out, "{}{NFD_EXAMPLES}", nerka_core::dsl::GRAMMAR)?;
        }
        [t, files @ ..] if t.eq_ignore_ascii_case("fields") => {
            if files.is_empty() {
                anyhow::bail!("help fields FILE…: give the files");
            }
            let paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
            let f = open(run, &paths)?.source;
            writeln!(out, "field\tkind\tcostly")?;
            writeln!(out, "raw\ttext\tno\t(the line as shown)")?;
            writeln!(out, "level\tlevel\tno\t(TRACE DEBUG INFO NOTICE WARN ERROR FATAL)")?;
            for d in f.schema() {
                let costly = if d.costly { "yes" } else { "no" };
                writeln!(out, "{}\t{}\t{costly}", d.name, agent::kind_name(d.kind))?;
            }
            if f.has_time() {
                writeln!(out, "@time\ttime\tno\t(a signal: the line's time)")?;
            }
        }
        [t] => match cmd.find_subcommand_mut(t) {
            Some(sub) => write!(out, "{}", sub.render_long_help())?,
            None => {
                anyhow::bail!("no help on '{t}': agent, skill, nfd, fields FILE, or a command (nerka help lists them)")
            }
        },
        _ => anyhow::bail!("help takes one topic: agent, skill, nfd, fields FILE…, or a command"),
    }
    Ok(())
}
