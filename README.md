# OpenButler Executor

> [!WARNING]
> **Pre-release: not ready for use.** The OpenButler ecosystem is not
> ready yet. The product is not usable in its current state, and no
> feature is guaranteed to work. Work on a stable release is in
> progress, and it will be published soon.

The origin executor behind [OpenButler](https://github.com/m4rs1l/openbutler):
a small standalone binary that runs on the machine where a workspace's
files live. It is a tool-independent runner bridge. The daemon sends one
command at a time; the executor spawns it under the machine's OS-native
sandbox (bubblewrap / Seatbelt / MXC where the platform offers one),
streams the output back in bounded chunks, and closes with one terminal
result. It knows no tool names, no catalog and no agent concepts — tool
semantics, gating and result shaping live entirely on the daemon side,
which translates each tool call into the command to run.

One executor process serves every client on the machine. Client
installers provision this binary at install time into the shared bin
directory (`~/.openbutler/bin`) and drive it through its verbs:

```sh
openbutler-executor            # serve: dial, subscribe, run commands
openbutler-executor --status   # report whether the serve is running
openbutler-executor --shutdown # stop the serve
openbutler-executor --enable   # register start-at-sign-in
openbutler-executor --disable  # stop and unregister
openbutler-executor --version  # name and version, for install-time probes
```

This binary never updates itself. Product updates (`openbutler update`)
replace it together with the daemon and CLI as one verified set.

The serve registers its own sign-in entry on first start under the
standard layout. The data directory comes from `OPENBUTLER_DATA_DIR`
(clients set it on the child); the sign-in the CLI's `login` writes
there is what the dial authenticates with. Wire compatibility is
negotiated at hello: the executor declares the protocol range and the
shell dialect it runs commands in, the daemon picks the highest common
version, and no overlap refuses with a sentence naming the side to
update.

Status: pre-release; the executor-door wire may still change.

## Install

Through a client installer (CLI or the umbrella bundle), which places
`openbutler-executor` in `~/.openbutler/bin`. Standalone archives
(`openbutler-executor-<version>-<platform>.tar.gz`) are published with
each release for direct placement by other installers.
