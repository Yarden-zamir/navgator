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
9. A list takes keys by pressing them, each key as it is, also Esc and Tab. One key ends it, and the field says so, with a button to stop without one. A list of things that the plugin knows, such as apps, takes them from what it offers while the user types. Nobody has to know how a name is written.
