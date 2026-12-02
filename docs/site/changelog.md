# Changelog

This page is for the operator reading what a release holds before an upgrade, with one section per release starting at
the first release, 0.1.0.

## Unreleased

- `deploy/compose.yaml` and the `docker run` example of the installation page name the images by the tag `latest`, where
  they named `0.1.0`. With it, `docker compose pull` fetches the newest release of the router and of the proxy, so an
  operator takes the router's backup of [Upgrades and renewals](../router/operations.md#upgrades) ahead of the pull.

## 0.1.0

Initial release.
