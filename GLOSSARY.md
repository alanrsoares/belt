# belt

The language of belt's tools. It starts with `webdriver` scripts and recordings, and grows when a term needs a fixed meaning.

## Scripts

**Verb**:
The word that starts a **Step**, such as `click` or `goto`.
_Avoid_: command, action

**Step**:
One instruction of a script: a **Verb** with its arguments.

**Held step**:
The **Step** that `if`, `unless` or `setup` carries and may run.
_Avoid_: inner step, nested step

**Unseen step**:
A **Step** that shows nothing on the page, so a **Scene** that waits for a page load keeps waiting past it.
_Avoid_: quiet step, preparing step

## Recordings

**Scene**:
A titled entrance in a recording. It plays across the next page load, or on the current page if a **Step** that is not an **Unseen step** comes first.

**Take**:
A part of a recording that is recorded, cached and repeated alone. A new one starts at each **Scene** that reaches a page load past only **Unseen steps**.
_Avoid_: clip, segment
