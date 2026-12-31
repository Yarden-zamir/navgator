---
state: implemented
part: launcher
pillars: [1, 4, 6]
---

# Text in pictures

Words in a screenshot or a copied picture find it. macOS reads them on this Mac, and nothing goes over a network. Each plugin with pictures says in its own spec what it keeps.

## Requirements

1. macOS reads printed text in the languages that it knows. Hebrew is not one of them in macOS 26.
2. Each picture is read once, one at a time, the newest first, in the background and behind all other work. A Mac that saves power or is hot reads nothing. It goes on with the next picture or when the panel shows.
3. The text of each picture is a file that only the user can read, and it is in memory. No cache, no log and no output has it.
4. A picture that takes longer than 30 seconds or cannot be read is tried once for each start of the app, and three times in all.
5. A text goes when its picture is not in the list any more, also when that happened while the app did not run. All of them go when the user turns the setting off, and what is read at that moment is not kept.
6. Of one picture, 4000 letters are kept, so that a search stays fast.
7. "Copy the text (OCR)" reads any picture when the user asks, with the setting on or off, and keeps nothing. Without a text it says so.
8. A program of its own reads each picture and ends, so the app takes no more memory for it.
