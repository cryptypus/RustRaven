# Traffic inspector

Two separate tools. The HTTP inspector has its own icon in the left bar. Packet capture is under Monitoring. Neither starts by itself.

| | HTTP inspector | Packet capture |
|---|---|---|
| Sees | Programs that use the Windows proxy, or that you point at it | All programs on a network interface |
| Can change traffic | Yes, with your rules and breakpoints | No |
| HTTPS | Readable for hosts you choose | Never decrypted |
| Changes in Windows | The proxy, while it captures | None |
| Rights | Standard user | Administrator |

## HTTP inspector

"Start capture" starts a proxy on this computer and enters it as the proxy of Windows. Browsers and most programs then go through it by themselves. "Stop capture" puts your own setting back.

Until Windows trusts the certificate for [decrypting HTTPS](#decrypting-https), every start asks for it first. "Start without it" captures as well, but HTTPS then shows only host, time and size.

- **If RustRaven crashes**, a small helper that runs along with it puts the setting back at once. After a power cut, the next start of RustRaven does. Until then you can turn the proxy off in Windows' settings under Network & internet, Proxy.
- **If you already use a proxy**, for example in a company, requests still go through it. A proxy script cannot be combined; you are told so and nothing changes.
- **Some programs ignore the Windows proxy.** Enter the address from the top of the page in their own settings, or use it directly: `curl.exe -x 127.0.0.1:8888 http://example.com/`
- **Without the Windows proxy**: open the capture settings beside the start button and turn it off. The port and the hosts to decrypt are there as well.

Only programs on this computer can connect to it. Requests are recorded with everything in them, including passwords and cookies. Sessions are deleted after the time set in Settings, or when you delete them. Single requests can be deleted too, which removes them from the disk, unlike "Clear the list". An exported HAR file contains the same content, so treat it like a password.

### The page

| Part | What it does |
|---|---|
| List | Every request with its kind, result, size, time and program. Errors are red. Right-click for actions. Select several with Ctrl, Shift or Ctrl+A to delete, export, copy or send them again |
| Inspectors | Request above, response below, as headers, query, formatted text, JSON tree, form, image, cookies, hex or raw. Ctrl+F searches in text |
| Composer | Writes a request by hand. "Edit in composer" starts from a recorded one |
| Filters | Leaves things out of the list without the filter language |
| Statistics | Sums, and the largest hosts, types and programs |
| Timeline | When each request ran and what took its time |

At the top: send a request again, let all held requests go on, clear the list, hold every request or response, and decrypt HTTPS.

### Decrypting HTTPS

Without it, HTTPS is passed on unread. You see the host, the time and the size.

The question at the start, or "Decrypt HTTPS" later, creates a certificate on this computer and asks Windows to trust it for your account. Windows asks you once more. From then on the HTTPS of all hosts is readable. To limit that, enter hosts in the capture settings, such as `*.example.com`, or `*, -*.bank.example` for all but some.

- **The certificate of the real server is always checked.** If it is not valid, the connection is refused and the list says why. This cannot be turned off.
- **Some programs accept only their own certificates**, and some, like Firefox, have their own list. Their first connection to a host fails. RustRaven then passes that program and host on unread, so it works at the next attempt.
- `curl.exe` on Windows also asks whether a certificate was withdrawn, which a private one cannot answer. Use `--ssl-no-revoke`.
- **Remove the certificate** in the capture settings when you are done. Whoever steals its key could pretend to be any website to you.

### Rules

The rule builder is under Rules. "New rule" offers templates. Many rules are quicker to make by right-clicking a request, such as "Always answer like this".

Rules apply to requests that begin after they are saved, from top to bottom. Drag them to change the order. The builder says how many requests of the latest session a rule fits.

- **Conditions** look at the host, path, address, method, parameters, program, headers and bodies, and at the status, size and waiting time of the response.
- **Marking**: highlight a request in a colour, or hide it in the list. Hidden requests are still recorded.
- **Breakpoints** hold a request or response until you send it on, change it or drop it.
- **Changing**: replace text in the address or body, set or remove headers, set the status, wait, block, or answer instead of the server.

A mark in the list shows which requests a rule applied to. Above the inspectors is what each rule did, with the values from before and after, and the changed headers and texts are marked. Sessions recorded before this existed do not have it. A condition on the response cannot change the request, because it was already sent. Headers that keep the connection working, such as `Content-Length`, are set by the proxy.

### Limits

- HTTP/1.1 only. Programs that insist on HTTP/2, such as gRPC clients, do not work through it.
- A WebSocket is passed on, and only its size is shown.
- Up to 2 MB of each body are kept for viewing. Bodies above 16 MB are passed on completely but not changed.
- 20,000 requests in one session. Later ones are passed on without being recorded.

## Packet capture

Uses Packet Monitor, which is part of Windows. Choose an interface and a size at which the capture stops. The program of a connection is looked up while capturing, so it can be missing for very short ones.

Recognised: Ethernet, ARP, IPv4, IPv6, TCP, UDP, ICMP, DNS, HTTP, TLS, QUIC, and others by their port. Of encrypted connections you see the addresses, sizes, times, and often the name of the server.

Traffic within this computer, including that between a program and the HTTP proxy, does not pass an interface and is not seen. Packets are kept up to 9,000 bytes each. If the computer is too busy, packets are missed, and their number is shown.

Finished captures are listed under Monitoring in the sidebar, where several can be deleted at once. They are pcapng files in `%LOCALAPPDATA%\RustRaven\captures`. Wireshark and other tools can open them. They follow the same retention as events.

## Filters

All parts have to hold. `-` in front excludes. Values can contain `*`, be in quotes, and start with `>` or `<` for numbers.

| HTTP inspector | |
|---|---|
| `host:`, `url:`, `method:`, `type:`, `process:`, `header:` | Text that is contained |
| `status:404`, `status:4xx` | |
| `size:>10000`, `time:>500` | Bytes of the response, milliseconds in total |
| `rule:` | Name of a rule that applied |
| `is:` | `failed`, `paused`, `changed`, `highlighted`, `hidden`, `tunnel` |

| Packet capture | |
|---|---|
| `ip:`, `source:`, `destination:`, `port:`, `host:`, `process:`, `interface:` | |
| `protocol:tls` | Also finds what is inside, so `protocol:tcp` includes TLS |
| `length:>1000`, `direction:in`, `connection:12` | |

Export writes what the filter shows.
