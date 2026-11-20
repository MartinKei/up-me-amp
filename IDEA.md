# amp-me-up

`amp-me-up` is supposed to a helper app around [amp](https://ampcode.com/)

This application has two main functionalities

## Threads Organization

The tool utilizes the existing REST API and SDK to sync the state of all threads and their sub-threads to a local database. This database should be sync in configurable intervals and allow quick lookup of what the threads are doing, and how they're related.

The tool should offer multiple UI views

1. a tree-like structure
2. a rendered graph which allows the user to see the whole world of all their active (= not archived) threads
3. a archive viewer which shows the archives threads

Each thread should offer UI actions:

- open directly in amp desktop app
- un/archive
- "fork" new thread -> basically start a new sub-thread which references the main one
- open folder in terminal (if herdr is running, execute an opening script which either checks if the worktree is already open within herdr and if it isn't, add the git worktree and launch it)

## Herdr/Amp Piping

The tool should also support a cli mode which allows command line tools to query state very fast (since it's happening on base of the sqlite DB). It should also allow, to execute scripts if the state of a amp thread changes to allow communication and pings to existing agents within herdr.