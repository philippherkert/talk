# Now

The client passes its end-to-end tests on Linux, its unit tests on Windows, and an install rehearsal in a
real Linux session (install, join, `/reload-plugins`, question answered, order refused). Next:
1. Install from the published link in a real session on Linux.
2. The first install on Windows. Watch for: does the monitor start in Git Bash, does it wake an idle
   session after an hour, does a closed session leave a listener behind?
3. Then: an encrypted round trip on Windows in CI, a smaller program, the server-side guide.

Known: a small model did not read a shortened message in full before it reacted to it.
