---
name: web-scenes
description: 'Writes scenes as pages of HTML and CSS that move. Use for tables, lists, comparisons, prices, code, chats and app screens, and whenever text has to flow.'
license: MPL-2.0
metadata:
  from: reframe
---

# Scenes in HTML and CSS

1. **Choose.** `edit_page` when text flows: tables, lists, cards, code, a screen of an app. `edit_graphic` when shapes matter: logos, arrows, paths, letters that move one by one, masks, devices in 3D, and whatever the user wants to move by hand. `to_graphic` of `edit_page` makes layers of a finished page when somebody wants to move single things; it then no longer lays itself out.
2. **Begin.** `<meta name="size" content="1920x1080">` in the shape of the video. `html { font-size: calc(0.16vw + 0.72vh) }` and every size in `rem`: then it fills 16:9, 9:16 and 1:1 alike. `body { width: 100vw; height: 100vh; overflow: hidden; padding: 8rem }`, places with flex or grid, and `flex-wrap: wrap` for what stands side by side.
3. **Fill the frame.** A title is 7 to 9rem, text 3.6 to 5rem, nothing below 2.6rem. Two fonts at most, from `list_catalog` `fonts`. No emoji: nothing draws them.
4. **Name things.** An `id` for every part you may change later, `data-control="Name"` on words for the user, and colours as variables on `:root`. With a brand kit use `var(--brand-background)`, `-surface`, `-text`, `-muted`, `-accent`, `--font-heading` and `--font-body`.
5. **Move with `@keyframes`.** `animation: rise 0.6s ease-out 0.3s both`: always `both`. One thing after another, 0.1 to 0.4 seconds apart, in the order it is read. Move `transform` and `opacity`. The scene ends with everything in its place, long enough to read it twice.
6. **What does not work:** scripts, links, `transition`, `:hover`, 3D, `backdrop-filter`, `drop-shadow()`, video. Lines of a table need `border-spacing: 0`, because `border-collapse: collapse` loses them. Up to 20 elements with `filter`, and few large shadows. For a moving picture put the page over the video clip and leave its background out.
7. **Change little.** For words use `text`, for one colour `style`, for many elements at once `rule`. Do not send the whole `html` again: it costs time and changes what nobody asked for.
8. **Mistakes** come back with their line and what to use instead. Put them right and go on.

**Check:** `look` with `from`, `to` and `count` 8 over the entrance, and once at rest. Nothing cut off, nothing covered, enough contrast. Then `check_edit`.
