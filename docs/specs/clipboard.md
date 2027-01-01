---
state: implemented
part: launcher
pillars: [1, 6]
---

# Clipboard

What the user copied, found like everything else.

## Requirements

1. What a password manager marks as secret is never kept, and nothing copied in one. (untested: it needs the clipboard of the user)
2. Only the user can read the history. It is in the folder of their notes and not in the cache.
3. What is forgotten is gone from every file, pictures too. The app and the command line each start from what is there now, so none of them brings it back.
4. A second copy of the same thing moves it to the front, and it stays one item.
5. How many, how many pictures and for how long is up to the user. 0 is no limit. What the user keeps never goes. Less room counts only once it stayed the same for a day, however it was set, so what the user passes while they choose takes nothing; a day that the clock jumped over does not count. More counts at once. While nobody can read the config, nothing goes. The age is by the clock, also for a Mac that sleeps. When the clock is more than a day away from the last look, nothing is too old until a day later. A second jump of less than 30 days while it waits says that the clock is right. So a clock that is wrong for less than a day takes nothing or, right after another jump, what has less than 30 days left. On a Mac that is used for less than a day once a month, only the number of clips counts.
6. A copy says what it is: a link, a path, a color, code, a mail address. Each has the actions that fit.
7. Its previews are private.
8. The history can be paused, and says so while it is.
10. Words in a copied picture find it only if the user turns that on. The text is beside the picture, and is forgotten with it.
11. To turn it off deletes what was kept.
12. Nothing of a clip is in the cache: no text, name, address, color or picture, also not in what another plugin shows of it.
13. A clip that is forgotten or too old is gone from the store too, with its picture, its text and its color, and nothing says that it was used. An old one goes also when nobody copies anything new.
14. A new password, and every other secret that navgator makes, goes to the clipboard with the mark that keeps it out of clipboard histories (`org.nspasteboard.ConcealedType`), from the app and from the command line. No log can have it.
15. What the user marks as secret is forgotten like any other clip, and the same text is not kept when it is copied again, by the app or anything else. Space around it makes no difference. Only a fingerprint stays, in the store: 20 bits of a hash with a random key of this store (SipHash-2-4). It has neither the text nor its length, and about one in a million other texts has the same one, so it proves no guess. When the clipboard still has the text, it gets the mark of 14 there. Pictures and files have no such action.
16. The shelf says how many such marks there are, and one action forgets them all.
