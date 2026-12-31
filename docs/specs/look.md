---
state: implemented
part: engine
pillars: [5]
---

# Look

Navgator has a character of its own, and the data is what one sees.

## Requirements

1. The picture of an item says which one it is: its own logo, the icon of its app or website, the avatar of its owner, in this order. A picture that comes later takes its place without moving anything.
2. The sign in the corner says what kind of thing it is, where the picture alone does not. The ring says how it goes. (untested: the gallery shows it to a person)
3. A theme is data. Each built-in one is whole and easy to read, light and dark. A file in the themes folder is one more.
4. A theme shows at once while the user goes through the list, and Esc brings the old one back.
5. `look.density` sets the height of rows. Cmd with plus, minus and 0 zooms everything in steps, and the app remembers it.
6. The width of the list can be dragged. In a narrow window, one pane shows at a time.
7. With "Reduce motion" on, nothing fades or spins, and only the user moves the eyes. (untested: it is a setting of macOS)
8. The eyes in the header look at the work and are no control: whatever they show stands somewhere else too.
9. A tag has the same color everywhere and always.
10. A picture of the web, of an app or of a project is kept small in the cache. A file of the user that shows as a picture, such as a copied one or a screenshot, is read again each time, and no copy of it is kept.
