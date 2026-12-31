---
state: implemented
part: engine
pillars: [1]
---

# Search

One language for the search box, the rules, the views, the `when` of an action or a preview, and the command line. Whoever learned it once can use it everywhere.

## Requirements

1. All terms of a query must hold. `!` or `-` turns one around. `a|b` is a choice. Words in quotes stand as they are.
2. `#` is a tag, `@` something above the item, `is:` a flag, `kind:` a kind, `in:` a source, `has:` and `files:` a file inside. Any other word with a colon asks for a fact, with `<` and `>` for numbers and times, such as `changed:<7d`.
3. A query reads back as it was written.
4. The better a word stands in a name, the more it counts: the whole name, its start, the start of a word, inside a word, only its letters in order. A name counts more than what is around it.
5. Between equal matches, what the user opened or changed last wins, then what is nearer: here, mine, of my groups, of others.
6. When nothing fits, names that are one or two letters away show under "Did you mean".
7. A finished filter becomes a chip. Backspace in the empty field takes the last one away. A filter that is only begun does not filter yet.
8. While a filter is typed, the values that the items have are offered with their counts. The arrow keys belong to them as long as there are any. A value with a line break or more than 80 bytes is not offered.
9. A view is some searches under one name in the config. `view:name` finds what one of them finds, also records and parts, each with a line of its own. An unknown name finds nothing.
10. When the lists hold fewer than 8 results for 3 or more letters or for an `@owner`, the sources are asked for more, 300 ms after the last key. A source that is `near` is always asked, and `in:` a source asks it for whatever was typed.
11. The results of the last live search stay until the new ones are there, and leave with the search.
12. `>` finds commands, the actions of the selected item and the values of the settings.
13. A search without a result says so and offers ways on.
14. A long text takes no longer to search than its length.
15. What is inside of an item counts less than any name, and its line says that the hit is in there. A word needs 3 bytes to be looked for inside, so the first letters stay fast.
