# Changelog

This page is for the operator reading what a release holds before an upgrade, with one section per release starting at
the first release, 0.1.0.

## Unreleased

- A proxy whose listen address lies beyond loopback, as in the image, answers `403 Forbidden` to a `CONNECT` whose
  target resolves to a loopback, link-local or unspecified address alone. Release 0.1.0 tunnels such a target, so a
  client that reaches a service on the proxy's own loopback through such a listener loses that road. A name that
  has other addresses too is tunneled to one of those. Each other target, the upstream of the two feature hosts and a
  listener on loopback work as in 0.1.0. [What a `CONNECT` gets](connect.md) holds the rule.
- `deploy/compose.yaml` and the `docker run` example of the installation page name the images by the tag `latest`, where
  they named `0.1.0`. With it, `docker compose pull` fetches the newest release of the router and of the proxy, so an
  operator takes the router's backup of [Upgrades and renewals](../router/operations.md#upgrades) ahead of the pull.

## 0.1.0

Initial release.
