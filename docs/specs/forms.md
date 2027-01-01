---
state: implemented
part: engine
pillars: [2, 7]
---

# Forms

Values for an action, a source, a rule or something new. There is one kind of form for all of them, so what the user learned in one works in each.

## Requirements

1. A form shows what would happen while the user types, and marks what is wrong.
2. Values are suggested from what is known here first, then from further away. A late answer reaches no other field.
3. After a failure the form comes back with its values.
4. Fields come and go with a choice, and each choice keeps what was typed for it.
5. The create sheet understands what was pasted or typed, such as an address, a branch or a name, and offers what can be made of it.
6. A plugin describes the values that it needs as a schema, and the form is drawn from it. No built-in schema ends as a field without a form.
7. A plugin gets each value as one word. Nothing that the user types is read as a command.
8. A schema can say the order of its fields, how a long choice stands in lines, and how far one step of a number goes. The arrow keys then change the number, within its limits.
9. Each field has its name, its hint, its control and what is wrong with it below each other in this order, whatever the control is. The one with the keyboard looks like a selected row, and comes into sight with a little of what is next to it.
10. A whole number takes the arrows and digits: the first digit starts a new one. It shows the value that holds without one, and says what its limits are when it is outside of them.
11. A list takes keys by pressing them, each key as it is, also Tab. One key ends it. Esc gives up, as in every recorder, and twice it is the key. A list of things that the plugin knows, such as apps, takes them from what it offers while the user types. Nobody has to know how a name is written.
12. A search is picked: what it asks about, then a value that the items have, with how many have it. Each part shows in plain words and can be taken out, the first items that fit show below, and the text of the search stays beside it. Both are the same search.
13. A schema can give names to the values of a choice. A value of the file that is none of them has a place of its own.
