---
state: implemented
part: engine
pillars: [6]
---

# Strangers

Navgator shows a lot that others wrote: readmes, websites, icons, branch names. None of it may do more than be seen.

## Requirements

1. A website that is not the user's own loads only after a yes. A fork does not make the website of a stranger one's own.
2. Nothing of a stranger reaches the user's own network: no address in a text, no icon, no redirect, no public name that leads there.
3. In the website preview, addresses and names that are private by themselves are blocked. WebKit looks names up itself, so a public name that leads to a private address is not. (untested: the second half is a known limit)
4. A picture in a text comes from the web, or from the folder that the text belongs to.
5. Only a normal file up to a limit is read, in every preview, for every picture and in each git folder. A pipe or a device holds up nobody.
6. Odd or endless texts and tags come to an end.
7. Nothing of an item gets into a shell. A name or a path is always one word.
8. Only a click of the user leaves the preview.
9. An address with a name of its own for a private place, in any spelling, is private.
