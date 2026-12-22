- **Core:** On Linux, transfers now prefer a temporary IPv6 address that
  rotates over time when the system has one, instead of an address that
  stays the same on a network. On all platforms, direct connections and
  address checks refuse to fall back to a hardware-derived (EUI-64) IPv6
  address (#405).
