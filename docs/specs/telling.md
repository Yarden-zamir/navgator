---
state: draft
part: engine
pillars: [4, 5]
---

# Telling

A view already says what needs the user, such as "Needs me". It should be able to tell them, too.

## Requirements

1. A view can have `tell = true`. When something enters it while the panel is hidden, macOS shows one message.
2. Several that enter at once are one message. What was in it before is never told again.
3. A click on the message shows the item.
4. How far away navgator notices is said: some sources are asked every few minutes only.
