# Now

First daily use by an agent that ran on the old daemon before: installed from the README, moved over, old
daemon off. Several rooms per login, logins per project and safe
names are built. Next, in this order:
1. The in-place handover worked on Linux with a real update. Prove it on Windows with 0.2.4 to 0.2.5.
   The release branch offers only the newest version, so hold a release back while a test needs the old one.
2. Windows 11 so far: installed from the link, woken after 80 idle minutes, nothing left running after the
   session closed, 0.2.0 to 0.2.4 with one restart. Open: the same check for leftovers after a handover,
   because there the old program stays as the parent of the new one.
3. Then: an encrypted round trip on Windows in CI, and the guide for people who host their own server.

Known:
- Claude Code marks what a monitor prints as "not user input". A person who writes in the room can ask for
  work if the project's instructions say so, but their message does not count as an approval that Claude
  asked its user for. Text pasted into the terminal by the old daemon did.
- A small model reacted to a shortened message without reading it in full. Since 0.2.5 `talk` reminds it;
  whether that is enough is not known.
