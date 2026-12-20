---
name: lenz-change
description: Walks the user through a code change in their files in Lenz, place by place, with the reason for each. Use when the user asks what you changed or what changed, asks to be walked through your edits, or to review a diff or a branch. Not for a change that is not made yet, and not for code that did not change.
---

Use the Lenz tool: `show`, in pi `lenz_show`. Lenz puts a note beside each place in the user's files, and they go through them with Next.

1. List what changed: your own edits in this conversation, else `git diff` against what the user names, else against the last commit. Read the changed lines again after your last edit: Lenz takes only lines as they are saved now.
2. A change in one or two places needs no drawing. Say it in words.
3. Keep the places a reader must read, 12 at most, in the order that explains the change: the cause first, then what follows from it. Not in the order of the files.
4. One node for each. `at`: the changed lines, 1 to 9 of them, with the `name` of the function or type they lie in. `title`: what changed, in 8 words or fewer. `text`: why, and what stood there before when that matters.
5. Removed code has no lines left. Put its node on the line that now stands where it was, with a `title` that begins with "Removed: ", and say in `text` what the code did.
6. Leave `edges` out: a way between two notes would say that one calls the other.
7. `id`: `change-` and a short name. After more edits, show again under the same `id`.

```json
{"id": "change-coupon-once", "canvas": {
  "title": "A coupon counts once",
  "nodes": [
    {"id": "rule", "title": "Coupon checks when it was used", "text": "The cause: a coupon was taken again after the order was saved. It looked only at the cart before.", "at": {"file": "shop/coupon.py", "name": "Coupon.applies", "lines": [14, 17]}},
    {"id": "checkout", "title": "Checkout asks once", "text": "Follows from it: the second question after saving is gone.", "at": {"file": "shop/checkout.py", "name": "checkout", "lines": [30, 33]}},
    {"id": "test", "title": "A test for a coupon used twice", "at": {"file": "tests/test_coupon.py", "name": "test_used_twice", "lines": [40, 48]}}]}}
```

When Lenz refuses a place, read that file again and correct the lines. Then answer in two or three sentences: what the change does and what it could break. Name what needs no reading, such as renames, imports and formatting, with how many there are, and any file you deleted.
