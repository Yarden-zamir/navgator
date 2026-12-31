---
state: implemented
part: launcher
pillars: [1, 2, 4]
---

# Screenshots

The pictures and films that the user took of their screen, to see and to paste one key later.

## Requirements

1. What macOS marked as a screenshot or a screen recording is one, whatever its name, its language or its format is. Nothing else is.
2. They are looked for where macOS puts them: in the folder that the user chose there, else on the Desktop. Not in folders below it, and without Spotlight.
3. The newest comes first, and the last 200 are in the list. One that was used or edited counts as new.
4. A new one shows when the panel opens, and within some seconds while it is open. Only the folder is asked, and nobody looks while the panel is hidden.
5. Enter pastes the file into the app behind the panel. A PNG can also be pasted as a picture without a file.
6. `in:screenshots` is all of them. A picture that was only copied is in the clipboard history, and `in:screenshots|clipboard what:picture` shows both in one order.
7. The same file in another source, such as the files, is one item, and it is the screenshot.
8. Words in a screenshot find it, unless the user turns that off. Nobody reads a recording. The texts are in the folder `screenshots` beside the notes, and [each picture is read once](picture-text.md).
9. To turn it off deletes what was kept.
