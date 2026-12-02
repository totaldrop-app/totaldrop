- **Core:** Relayed transfers outside privacy mode now probe for direct UDP
  paths in the background and migrate onto a verified direct path when one
  opens, parking and closing the relay connection without interrupting the
  transfer or changing session keys and peer verification (#32).
