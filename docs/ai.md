# AI features

Lenz Code and Lenz SQL work with your own Claude Code or pi. Ask the agent in Lenz's terminal how some code works, and it shows the
answer in your files, as numbered steps with a note beside each, or as a canvas in a tab of its own. Lenz itself asks no
model, keeps no key or account and changes none of the agent's settings.

In Lenz SQL the agent answers questions about your data instead, with a chart, a table or a dashboard: see
[Work with an agent](sql.md#work-with-an-agent). How to start one, and what Lenz leaves on your machine, is the same.

Everything here works the same in the window (`lenz-code`) and in the terminal app (`lenz-code-tui`). The
[reference](tui.md#ai-features) has every detail, including the keys and how narrow windows show each part.

## What you need

- Lenz Code or Lenz SQL on Linux or macOS. The Windows build has no AI features, as Lenz has no terminal there yet.
- [Claude Code](https://code.claude.com/docs/en/setup) or [pi](https://pi.dev), installed, on your `PATH` and signed in.
  Lenz opened from Finder or the Dock looks in the usual folders; for any other, such as nvm's, see
  [the PATH Lenz Code has](code/providers.md#the-path-lenz-code-has).
  Lenz is tested with Claude Code 2.1.351 and pi 1.10.0 on Linux; macOS is not tested yet.

## Turn them on

AI Features are off until you turn them on. While they are off, Lenz shows no other AI command anywhere, starts nothing, opens
no port and writes no file for an agent.

1. Choose **AI Features** in the application menu, or type it in the command palette (Ctrl/Cmd+Shift+P, F10 or double
   Shift).
2. Lenz says what an agent will hear. Turning the setting on is your permission for that, in every project.

The setting is saved, and the window and the terminal app read the same value (`ai_features` in `settings.json`). Lenz SQL has
its own: turning it on in Lenz Code does not turn it on there.

## What an agent hears

With AI Features on, an agent that is connected to Lenz hears, without another question:

- the lines you select;
- the places you send it with **Ask Agent About This** (the selection or the caret's line) and **Ask Agent About This File
  or Folder** (the explorer; every selected entry, when several are);
- the errors Lenz finds in a file;
- the names of files with unsaved edits.

The agent sends what it uses to the model it is set up with, which may be in the cloud, for pi as well. Lenz sends nothing
anywhere itself.

## Start an agent

- **Start Claude Code** or **Start pi** in the Terminal menu, or `+` in the agent panel. The agent runs in the agent panel,
  at the right of the window at first; **Move** in its heading puts it at the left, the right or the bottom.
- Or type `claude` in any terminal tab of Lenz.

The status bar names the agent you used last and what it does: `Claude: ready`, `pi: working`, or `Agent: not connected`.
A `claude` in a terminal outside Lenz can connect with `/ide`: it hears what you select, but shows
no Walkthrough. A `pi` you type yourself is not
connected: start pi from Lenz.

## Ask it to show you

Ask in your own words; there is nothing to install.

| You ask | You get |
|---|---|
| "how does checkout work? show me" | A **Walkthrough**: the steps in your files, each numbered, with a note beside its line |
| "where does this value come from? show me" | The same, following the value |
| "sketch checkout for an empty cart" | One function, with a value on each of its lines that runs |
| "before you change anything, show me how you would split Cart.total" | A canvas that switches between the code **Now** and **After** the change; the agent edits nothing until you agree |
| "walk me through what you changed" | A note on each place it changed, with the reason, in the order that explains the change |

Before the agent runs your code to see real values, it is told to ask, once in a conversation, whether to run it or to
work the values out from the code; say which in your question, and it does not ask. A
value seen in a run says **in a run**; one the agent worked out says **e.g.**

By name these are the skills `/lenz:lenz-sketch`, `/lenz:lenz-plan` and `/lenz:lenz-change` in Claude Code, and
`/skill:lenz-sketch`, `/skill:lenz-plan` and `/skill:lenz-change` in pi.

## Read what it shows

- **In the files**, the Walkthrough shows **Step 2 of 5** over the code, with **Previous**, **Next** and **Show as Canvas**.
  The line from one step down to the next is solid where Lenz finds the call in the code, and hollow where it finds none.
- **A canvas** is the same in a tab of its own. **Lines** walks it stop by stop; **Sheet** shows every stop's code whole,
  with the agent's notes beside it. The **Lines** and **Sheet** switch over the canvas changes the look of every canvas, and
  Lenz keeps your choice.
- **A map** is a canvas where several things travel through the code, an order and its money for example, each on a line
  of its own.
- **The key** at the foot of a canvas names each sign it uses.
- **Show in Files** goes from a canvas to the files, and **Go to Canvas** back.

## Keep a canvas

**Save As…** over a canvas writes it as `<name>.canvas.json`, to keep, commit or send. Opening the file shows the canvas
again, over the code of the folder that is open, and **Show in Source** shows its text. A canvas file from someone else is
only data: it runs nothing, fetches nothing and asks no agent anything.

## Turn them off

Choose **AI Features** again. Lenz closes the connection, the Walkthrough and the canvases. Agents that still run go on in
the Terminal panel, as in any terminal.

## What Lenz leaves on your machine

- While a window with AI Features is open, a lock file that only you can read sits in Claude Code's `ide` folder, as other
  editors keep one, beside a private folder of Lenz's. Both go when the window closes; what a killed Lenz leaves, the next
  one removes.
- Lenz starts pi with an extension from that private folder (`pi -e`) and writes nothing to pi's own folder.
- Lenz never changes Claude Code's or pi's settings, sign-in or permissions.

## Limits

- Part of Claude Code's connection is not in its documents, so another version may not connect. It then works as in any
  terminal.
- Lenz does not record an agent's edits yet: the notes of "walk me through what you changed" are the agent's word.
- Other agents, Codex among them, run in the terminal but are not connected.
