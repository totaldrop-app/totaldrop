- **Linux:** Add a strictly confined `core24` + `kde-neon-6` Snap recipe
  (`packaging/snap/snapcraft.yaml`) with least-privilege `personal-files`
  plugs, `$SNAP_REAL_HOME` theme/downloads support, a session D-Bus slot,
  and CI build, content, version, and loopback smoke checks (#762, #726).
