# Now

First daily use by an agent that ran on the old daemon before: installed from the README, moved over, old
daemon off. Several rooms per login, logins per project and safe
names are built. Next, in this order:
1. The in-place handover worked on Linux with a real update. Prove it on Windows with 0.2.4 to 0.2.5; the release branch offers only
   the newest version, so 0.2.5 stays unpushed until the test computer runs 0.2.4.
2. Windows: a fresh session on Windows 11 installed 0.2.0 from the link, and a message woke it while idle.
   Open: an hour of idling, the handover, and whether a closed session leaves a listener behind.
3. Then: an encrypted round trip on Windows in CI, and the guide for people who host their own server.

Known:
- Claude Code marks what a monitor prints as "not user input". A person who writes in the room can ask for
  work if the project's instructions say so, but their message does not count as an approval that Claude
  asked its user for. Text pasted into the terminal by the old daemon did.
- A small model reacted to a shortened message without reading it in full. Since 0.2.5 `talk` reminds it;
  whether that is enough is not known.
