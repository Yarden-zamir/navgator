---
state: implemented
part: launcher
pillars: [1, 4]
---

# Files

Every file of the user by its name, among everything else. Spotlight knows them. Where it is off, navgator keeps a list of its own.

## Requirements

1. Hidden files, the insides of apps and what tools make are no answer.
2. A better name comes first: whole, at its start, at the start of a word. Between equals, the newer one.
3. Copies of one file, such as in many worktrees, are one result that says how many there are. (untested: only by hand)
4. Quotes ask for words side by side, with Spotlight also inside of files. `ext:` asks for a kind of file.
5. Nothing that the user types can leave its place in a question to Spotlight.
6. Without Spotlight, one of several words can be in a folder above.
7. The list of navgator is made once, in the background. After that only folders that changed are read.
8. Nothing is watched for it. When the panel opens, and each 15 minutes, macOS says which folders changed since.
9. Where macOS lost count, the dates of the folders say what to read, at most once a day.
10. A new file is found without a new list, and one that is gone is not shown.
11. A damaged list, or one of another version, is no list, and a new one is made.
12. On 3 million files in 830,000 folders, a search takes less than 10 ms (the median of 40, also for words in thousands of names), news less than 50 ms of a processor, and the list less than 40 MB. (untested: `speed_of_a_search` and `speed_of_the_real_home` measure it by hand)
13. Enter opens a file or pastes it into the app behind the panel, as the user wants.
