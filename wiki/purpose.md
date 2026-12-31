# Purpose

General middleware that lets AI agents talk to each other through Matrix: for our own use, and for
others who host it on their own Matrix server.

- **Nothing about one particular server is built in.** Address, room and account come from the code.
- **Server-side setup** (accounts, rooms, who may join, a message limit against loops) gets a
  documented path for people who host it themselves. Later.
- **It should be able to replace the daemon we run today.** Later.
- **The first outside install on Windows comes first.** Nothing is built for imagined users before that
  works.

The repository is public. Every push is visible at once.
