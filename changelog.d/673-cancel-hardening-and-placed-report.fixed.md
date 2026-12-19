- **Core:** Stopping a send now sends `Control::Cancel` in parallel with
  draining active send tasks even when a stream observes the stop first, so
  a flow-control-blocked stream cannot delay cancellation by up to 2 s
  (#673).
