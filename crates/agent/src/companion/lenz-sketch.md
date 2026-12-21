---
name: lenz-sketch
description: Shows one function or method in Lenz with the values of one concrete case on its own lines. Use when the user asks for a sketch, what a function does with a given input, or which values its lines have. Not for a way through several functions.
---

Use the Lenz tool: `show`, in pi `lenz_show`.

1. Read the whole function, and what it calls as far as the values depend on it.
2. Take one case: the input the user named, else an ordinary one. The `title` names both: `checkout: gold customer, one book`.
3. Go through the function with that input in the order it runs. Make one node for each line that runs and sets, checks or returns something. `at`: that one line, and the function's `name`. `title`: the name or the expression as the code writes it. `value`: what that own line holds or returns after it runs, as the language prints it; what a caller makes of it goes in `text`. A line that does not run gets no node. In a loop, give the value after the last round, say the round in the loop's first node's `title`, such as `sku, count (last of 2 rounds)`, and add an edge from the loop's last node back to its first.
4. `text`: one sentence, only where the line does not show why.
5. `edges`: from each node to the next, with a `label` where the way has a condition, worded so that it follows "when", such as `3 or fewer left`. Lenz draws them thin, since they run on in one function.
6. Keep to 12 nodes. In a longer function leave out the lines that only pass a value on.
7. Values from a real run, or worked out from the code? The user chooses. Unless they have said which, ask before you run any of their code, once in a conversation, and wait for the answer. Offer the two as choices to pick from where your tools can, and say what you would run and what it would touch, such as files, a database or a network. If you cannot ask, work them out and run nothing. Where you are not sure of a value, say so in `text`.
8. To run it, use a scratch file or a test, in your own shell. Never put prints into the project's files. Set `from_run` on the nodes whose values you saw printed, and do not repeat those in `text` or `title`: a saved drawing leaves out only the values. Leave out secrets and personal data.
9. `id`: `sketch-` and the function's name. Another case is another drawing with an id of its own.

Then say in one or two sentences which case it is and how it ends.
