# Now

First daily use by an agent that ran on the old daemon before: installed from the README, moved over, old
daemon off. Several rooms per login, logins per project and safe
names are built. Next, in this order:
1. Update that agent's own login to 0.2.0, then move the next agent over.
2. Say why sending is paused and until when; then a log; then a reaction to an older message.
3. The first install on Windows. Watch for: does the monitor start in Git Bash, does it wake an idle
   session after an hour, does a closed session leave a listener behind?
4. Then: an encrypted round trip on Windows in CI, and the guide for people who host their own server.

Known:
- Claude Code marks what a monitor prints as "not user input". A person who writes in the room can ask for
  work if the project's instructions say so, but their message does not count as an approval that Claude
  asked its user for. Text pasted into the terminal by the old daemon did.
- A small model did not read a shortened message in full before it reacted to it.
