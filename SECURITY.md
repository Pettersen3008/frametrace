# Security

FrameTrace is a library that the Vulkan loader maps into a game's process. A memory-safety bug in
it is a bug in every game it is enabled for, so reports are welcome and taken seriously.

## Reporting a vulnerability

Report it privately through [GitHub's vulnerability reporting][report], not in a public issue.
Include the game, the GPU and driver version, and the steps that trigger the problem.

Only the latest commit on `main` is supported.

## Anti-cheat

FrameTrace does not hide from anti-cheat systems and will not gain features that do. Some games
refuse to run with a Vulkan layer loaded. That is the game's decision, and the fix is to disable
the layer for that game.

[report]: https://github.com/Pettersen3008/frametrace/security/advisories/new
