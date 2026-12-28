//! What a window offers an agent: its tools, its skills and its name. The app says it; the connection carries it.
use std::time::Duration;

use serde_json::{Value, json};

use crate::canvas;

/// One tool, as the model reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub name: &'static str,
    /// What pi's screen calls it.
    pub label: &'static str,
    /// When to use it and how. Claude Code cuts it after 4,096 characters.
    pub description: String,
    /// The schema of its arguments.
    pub schema: Value,
    /// pi's one line for its list of tools, without which it leaves the tool out, and a guideline beside it, which names
    /// the tool as pi does ([`Tool::in_pi`]).
    pub snippet: &'static str,
    pub guideline: String,
    /// Why the agent need not ask the user before it uses the tool.
    pub harmless: &'static str,
    /// The longest an agent waits for the answer, and what it is told then. Claude Code itself gives up after 60 s.
    pub wait: Duration,
    pub late: &'static str,
}

impl Tool {
    /// The name a tool has in pi, where a plain "show" could be another extension's.
    pub fn in_pi(name: &str) -> String { format!("lenz_{name}") }
}

/// A folder `skills/<name>` with this `SKILL.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: &'static str,
    pub text: String,
    /// Whether pi gets it too: one whose words are about Claude Code's own names is not for pi.
    pub pi: bool,
}

/// What an app offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// The app's name, by which Claude Code lists its editor.
    pub app: &'static str,
    /// What its plugin does, in a few words.
    pub about: &'static str,
    /// What Claude Code tells the model of the server as a whole.
    pub instructions: String,
    pub tools: Vec<Tool>,
    pub skills: Vec<Skill>,
}

impl Offer {
    pub fn tool(&self, name: &str) -> Option<&Tool> { self.tools.iter().find(|t| t.name == name) }

    /// Lenz Code's: the tool that shows a canvas in the user's files, and the skills that use it.
    pub fn lenz_code() -> Offer {
        let mut skills = vec![Skill { name: SHOW, pi: false,
            // A JSON string is a YAML one too.
            text: format!("---\nname: show\ndescription: {}\n---\n\nAnswer with the tool `{SHOW}` of the server `lenz`. Its description says how.\n", json!(WHEN)) }];
        skills.extend(SKILLS.map(|(name, text)| Skill { name, text: text.into(), pi: true }));
        Offer {
            app: "Lenz Code",
            about: "Shows code in Lenz Code",
            instructions: format!("The user works in Lenz, an editor, beside this terminal. The tool {SHOW}: {WHEN}"),
            tools: vec![Tool {
                name: SHOW, label: "Show in Lenz", description: format!("{WHEN}\n{HOW}"), schema: canvas::schema(),
                snippet: "Show code, a flow or findings inside the user's own files in Lenz, their editor",
                guideline: WHEN.replace("Use it", &format!("Use {}", Tool::in_pi(SHOW))),
                harmless: "Lenz only shows it", wait: Duration::from_secs(10),
                late: "Lenz did not answer in time, so nothing is shown. Go on in the terminal.",
            }],
            skills,
        }
    }
}

const SHOW: &str = "show";
/// The skills both agents get: one function with the values of one case, and a change before it is made.
const SKILLS: [(&str, &str); 3] = [("lenz-sketch", include_str!("lenz-sketch.md")), ("lenz-plan", include_str!("lenz-plan.md")), ("lenz-change", include_str!("lenz-change.md"))];

/// When to use the tool: the model reads it with the tool, with the server's instructions and as the skill's description.
pub const WHEN: &str = "Shows code, a flow or findings inside the user's own files in Lenz. Use it when the user asks how something works, \
where something is used or what a change affects, when they say \"show me\", and when an answer is about more than two places in the code.";

/// How to find out, which form fits and what the fields hold. With `WHEN` at most 4,096 characters: Claude Code cuts the rest.
const HOW: &str = "\
Find out first, then draw.
1. Follow one real case from where it starts to what the user would notice. Do not stop at a return: go on to what the caller does with it.
2. Change one condition of that case, say what should happen then, and check it in the code.
3. Look for what would prove you wrong: a check before it that ends the case, a step after it that undoes it, another caller.
4. Show only lines you have read. Where `text` says more than the code does, say how you know: read, seen in a run, or a guess. A comment or the name of a test says what was meant, not what happens.
Values from a real run, or worked out from the code? The user chooses. Unless they have said which, ask before you run any of their code, once in a conversation, and wait for the answer. \
Offer the two as choices to pick from where your tools can, and say what you would run and what it would touch, such as files, a database or a network. \
If you cannot ask, work them out and run nothing. A drawing without values needs no question.
Use the smallest form that answers:
- One or two places: words only, no drawing.
- A way through the code: steps, with `edges`.
- Several things that travel, such as an order and its money, and where they meet: a map.
- Separate findings: notes, without `edges`.
- One function with the values of one case: a sketch, one node for each line that runs, with its `value`.
- A change that is not made yet: steps or a map with two `states`, Now and After, and no edit before the user agrees.
- What you changed: notes, without `edges`, on the changed lines as saved now, in the order that explains the change.
`canvas` has the `shape` `steps` or `map`.
- nodes: 3 to 12 steps in the order the user should read them. `at`: the file, `name` (the function or type the lines define or lie in), and `lines` [first, last] as saved: the 1 to 9 lines that matter. `title`: at most 8 words. `text`: one or two plain sentences that say what the code cannot. `value`: one example as the language prints it, where it helps: what the step's own line holds or returns; what the caller or the user sees in the end goes in its `text`.
- edges: `from`, `to` in the order it runs, with a short `label` where the way has a condition, worded so that it follows \"when\", such as `3 or fewer left`. `at`: the line that leads on to the next step, such as the call, the branch or the assignment. A loop has an edge from its last step back to its first, and its first step's title says the round, such as `sku, count (last of 2 rounds)`. Lenz draws a way solid when it finds the next step called there, thin where it runs on in one function or returns, else hollow. A check that can end the path early has an edge to its outcome, a node of `kind` note without `at`.
- lines, on a map only: what travels, 2 to 5 of them, the main one first, each with `id` and `label`. Then every edge says its `line`. A map takes up to 25 nodes. A table, a queue or another service is a node of `kind` data without `at`.
- Separate findings, such as places with the same mistake, have no edges.
- states: the first is the code as it is. A node that changes says in `in`, by the id of the later state, its new `text` and `code`; a new one has `states` and `code` but no `at`; one that goes away has `states` with the first only.
Show again under the same `id` to change it. Lenz checks every place and answers with what to fix. The steps hold the explanation: afterwards answer in a few sentences, without repeating them.";
