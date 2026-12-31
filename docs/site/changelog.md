# Changelog

This page is for the operator reading what a release holds before an upgrade, with one section per release starting at
the first release, 0.1.0.

## Unreleased

- Each release archive and the image hold `THIRD-PARTY-LICENSES.txt`, the notices of the third-party code in the binary,
  beside `LICENSE`. In the image both files stand under `/usr/share/doc/phoebis-proxy/`.

## 0.1.1

- A proxy whose listen address lies beyond loopback, as in the image, answers `403 Forbidden` to a `CONNECT` whose
  target resolves to a loopback, link-local or unspecified address alone. Release 0.1.0 tunnels such a target, so a
  client that reaches a service on the proxy's own loopback through such a listener loses that road. A name that
  has other addresses too is tunneled to one of those. Each other target, the upstream of the two feature hosts and a
  listener on loopback work as in 0.1.0. [What a `CONNECT` gets](connect.md) holds the rule.
- `deploy/compose.yaml` and the `docker run` example of the installation page name the images by the tag `latest`, where
  they named `0.1.0`. With it, `docker compose pull` fetches the newest release of the router and of the proxy, so an
  operator takes the router's backup of [Upgrades and renewals](../router/operations.md#upgrades) ahead of the pull.
- At `debug`, the line of a closed tunnel names the copy that ended the tunnel, from the client or from the far side,
  and the error of that copy where it has one. The proxy's own limit of five minutes on a write that takes no byte is
  one of these errors. A program that reads the line of 0.1.0 finds more text behind the duration. [Logs](logs.md)
  holds the form.
- `cannot reach the upstream` is written at the default level for a failed connect of a feature host alone. Release
  0.1.0 also writes it where a client's own `CONNECT` names the upstream's host and port and fails. The failure of such
  a `CONNECT` now shows in its `debug` line alone.

## 0.1.0

Initial release.
