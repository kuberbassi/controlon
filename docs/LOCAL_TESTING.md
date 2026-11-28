# Test before release

The repo does not have installable apps yet. Use this checklist once both apps
and the live connection are ready.

## Two-phone play

- Connect two different phones and check that they get different player slots.
- Press every button, trigger, and stick on each phone; confirm only its own
  virtual pad changes.
- Start the game before connecting the phones, then connect them in either
  order. Player assignments should stay the same.
- Disconnect one phone while holding a button. Its pad must release; the other
  pad must keep working.
- Reconnect both phones in reverse order and confirm each slot is restored.
- Trigger vibration for each player separately. Only the matching phone should
  vibrate.
- Repeat in one Steam game and one retro emulator.

## Desktop behavior

- Start Windows with auto-start on and off; check both tray and window modes.
- Close the window and confirm the tray behavior matches Settings.
- Check idle CPU and memory, then measure input latency during play.
- Install, update, restart, and uninstall the app. Try portable mode from a
  writable folder and a read-only folder.
- Interrupt an update and confirm the previous working version still starts.

## Release rule

Do not publish an installer or tag a release until the owner has installed it
and completed the local play checks. The current GitHub Actions workflows run
core checks and publish the website only; they do not create releases.
