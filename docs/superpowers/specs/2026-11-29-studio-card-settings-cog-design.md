# Studio card settings only through a cog (design)

Status: approved by the owner on 2026-11-29. Small change.

## Intent

A click on a canvas card must never open its settings by accident. The canvas is a
viewport: a click or a hover shows details only. The settings open only from a settings
icon (cog) on the card. The owner improves the details later.

## Decisions (owner, 2026-11-29)

1. A click on any card selects it: its path lights, and the details popover opens. It does
   not open the settings or the editor.
2. Each card that has settings has a cog icon on its top corner, as the WAN card has today.
   Only the cog opens the settings:
   - Core and Distro cards: the router editor (a missing router: its setup step).
   - LibreQoS card: its setup step panel.
   - WAN and group cards: the node settings.
   - Service cards have no settings and no cog.
3. Remove the double click and the second Enter that open the settings.
4. Remove the "Open full settings" button from the details popover.
5. Hover shows details only.

## Approaches

One sensible way: keep the current cog of the WAN card (a sibling button on the card
corner, because buttons cannot nest) and give the same cog to the other cards. A context
menu or a long press was not considered: the owner asked for an icon.

## Left to the builder

- The cog label: "Configure <card name>" (LibreQoS: "Configure LibreQoS").
- The keyboard: Enter or Space on a card selects it; the cog is the next Tab stop.
- The browser checks that opened an editor by a card click now click the cog.
