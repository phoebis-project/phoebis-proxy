# What a `CONNECT` gets

The proxy serves one kind of request, `CONNECT`, over plain HTTP. It reads the request line
`CONNECT <host>:<port> HTTP/1.1` and the head up to its blank line, and the target decides where the bytes go:

| Target | Destination |
| --- | --- |
| `api.anthropic.com` or `mcp-proxy.anthropic.com` on port 443 | the upstream, which is the router's feature listener |
| each other target, the two hosts on another port among them | the target itself, unless the proxy refuses it by the rule below |

The proxy compares the target's host with the two names without case and without a trailing dot. The two names are fixed
in the program and are no setting, since the router's certificate authority is bound to the same two names. A `CONNECT`
for one of the two on port 443 goes to the upstream and to no other destination: a tunnel to the real host would let the
client finish its TLS there and send it the router key. The proxy's own machine resolves the name of each other target.

Where the [listen address](settings.md) lies beyond loopback, the proxy refuses a target that resolves to an address of
one of these kinds, so that a client on another machine cannot reach through the proxy what the proxy's machine serves
to itself or to its link:

| Kind | Addresses |
| --- | --- |
| link-local | `169.254.0.0/16`, `fe80::/10` |
| loopback | `127.0.0.0/8`, `::1` |
| unspecified | `0.0.0.0`, `::` |

An IPv4-mapped IPv6 address counts as its IPv4 address. From a name with several addresses the proxy drops each address
of these kinds, and it refuses the name where none is left. It looks a name up once and connects to an address that
passed. A private address, such as `10.0.0.1`, passes. A feature host on port 443 goes to the upstream wherever that
stands, and a proxy that listens on loopback refuses no target.

A request gets one of five answers:

| Answer | When |
| --- | --- |
| `200 Connection established` | The TCP connection to the destination stands. The tunnel follows. |
| `400 Bad Request` | The proxy cannot read the request line, or a `CONNECT` names a version other than HTTP/1.x or a target that is no host with a port, a host with an empty label among them, such as a name with two trailing dots. |
| `403 Forbidden` | The listen address lies beyond loopback, and the target resolves to loopback, link-local or unspecified addresses alone. |
| `405 Method Not Allowed` | The request has a method other than `CONNECT`, a plain HTTP request in absolute form among them. The answer carries `Allow: CONNECT`. |
| `502 Bad Gateway` | The connection to the destination fails or takes longer than ten seconds, the lookup of its name included. |

Each of 400, 403, 405 and 502 has an empty body, and the proxy closes the connection behind it. A 502 for a feature host
means that the proxy cannot reach the router.

Behind a 200 the proxy copies bytes in both directions until one side closes, and then closes the other. It reads none
of them. A tunnel has no idle limit, and TCP keepalive is on for both of its sockets, so a dead peer ends it. The proxy
sets no keepalive time, so the system's timing decides. On Linux's defaults, 7,200 idle seconds and then nine probes 75
seconds apart, that ends a tunnel about two hours and eleven minutes after the last packet from its dead peer. Where a
write toward one side waits five minutes without that side taking a byte, the proxy closes both sides. Each byte the
side takes starts the five minutes again, so a slow reader keeps its tunnel however long the transfer runs.

A client has 30 seconds to send its `CONNECT` head, and a head takes 8 KiB at most, its blank line included. The proxy
closes a connection that passes either bound and sends no answer.
