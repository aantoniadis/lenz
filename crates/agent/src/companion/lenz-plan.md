---
name: lenz-plan
description: Shows how code is now and how a planned change would leave it, in Lenz, before any file is edited. Use when the user asks for the plan of a change or a refactoring, says "before you change anything", or asks how the code would look after it. Not for a change that is made already.
---

Use the Lenz tool: `show`, in pi `lenz_show`. One canvas holds both: the user switches between Now and After.

1. Read the code the change touches and what calls it. Edit nothing yet.
2. Choose the form. One way through the code: `steps`. More than one thing that travels, such as an order and its money, or work that moves to other classes or services: `shape` `map`, with its `lines`, and on each edge its `line`.
3. Draw the code as it is: the stops the change touches and those that lead there, in the order it runs. `at`: the lines as saved, with their `name`.
4. Add only what differs after the change.
   - A stop that changes keeps its `id` and its `at`. `in.after` has what it does then as `text`, and its new `code`.
   - A new stop has `states` `["after"]` and its `code`, and no `at`. Its `text` says which file it goes into.
   - A stop that goes away has `states` `["now"]`.
   - Any other stop is the same in both. Leave `states` out.
5. `edges`: a way shows wherever both its stops do. Give it `states` only when it goes away or comes while both stops stay.
6. `code`: the whole function as you would write it, or the part that changes when it is longer than 30 lines. Lenz marks it as not written yet.
7. `text`: what gets better, what can break, and what you did not check. Do not repeat the code in words.
8. `id`: `plan-` and a short name. When the user wants it otherwise, show the whole drawing again under the same `id`.

```json
{"id": "plan-split-total", "canvas": {
  "title": "Split Cart.total",
  "states": [{"id": "now", "label": "Now"}, {"id": "after", "label": "After"}],
  "nodes": [
    {"id": "total", "title": "Cart.total", "text": "Adds up and takes the discount off.", "at": {"file": "cart.py", "name": "Cart.total", "lines": [12, 18]},
     "in": {"after": {"text": "Only puts the two together.", "code": {"language": "python", "text": "def total(self):\n    return self.discounted(self.subtotal())"}}}},
    {"id": "subtotal", "title": "Cart.subtotal", "text": "Goes into cart.py.", "states": ["after"], "code": {"language": "python", "text": "def subtotal(self):\n    return sum(line.price for line in self.lines)"}}],
  "edges": [{"from": "total", "to": "subtotal"}]}}
```

Then say in two or three sentences what changes and what could break, and ask whether to go on. Edit no file before they agree. After the edits Lenz marks by itself which stops have changed since.
