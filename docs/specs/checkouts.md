---
state: implemented
part: launcher
pillars: [6, 2, 7]
---

# Checkouts

Clones, bare repos and worktrees. Navgator makes, moves and removes them all day, often for agents that wrote things nobody pushed.

## Requirements

1. A plain clone and a bare repo with worktrees can do the same. A new worktree goes where the repo has its others.
2. Nothing goes that exists only here: uncommitted changes, ignored files, commits without a remote, or another worktree inside. Navgator lists them and asks for exactly these. The yes counts for that worktree and those files.
3. Commits that only the log of a worktree leads to are kept under `refs/navgator/kept/` when it goes, and the message says so. A log that git cannot read counts as one with commits.
4. A worktree whose disk or parent folder is away, or that is locked, is never forgotten.
5. A switch, an update or a fetch never writes over a change, an ignored file or a commit that is only here.
6. A failure on the way leaves no trace. A stop counts until the last step.
7. A pull request opens in its last version, in a worktree of its own.
8. A clone that failed leaves nothing behind, and takes away what an earlier one left. One that broke at its end makes no empty clone.
9. Without a network, what can be done here still works, and the rest says why not.
10. No program of git can hang the app or ask for a password in a place where nobody sees it.
11. A repo is found wherever it is, once, also through links. A folder that only holds repos is a group and no project.
12. One repo has one name, however its address is written.
