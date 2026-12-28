# Extensions and indicator lists

## Extensions

An extension is a folder with rules and indicator lists. RustRaven never runs code from one. It reads only the files below; anything else in the folder has no effect.

```text
my-extension/
  extension.toml
  rules/*.yaml
  indicators/*
```

```toml
id = "my-extension"
name = "My extension"
version = "1.0.0"
author = "Who made it"
description = "What it adds."
requires = "0.1.0"                      # lowest version of RustRaven
permissions = ["rules", "indicators"]   # which of the two folders it uses
```

Add one in Settings under Lists and extensions. It is copied to `%LOCALAPPDATA%\RustRaven\extensions` and stays off until you allow it. The permission belongs to the exact content: if any file changes later, the extension is off until you allow it again.

## Indicator lists

A list contains addresses, networks, domains or SHA-256 hashes: one per line, as CSV, or as a STIX 2.1 bundle. Lines that cannot be read are reported and left out. An event that contains an entry raises an alert which names the list and the entry.

Lists are imported from a file or downloaded. A download is the only network request RustRaven ever makes. It happens when you ask for it, uses HTTPS only, and sends nothing but the request, from which the server learns your network address. Lists are not updated by themselves.
