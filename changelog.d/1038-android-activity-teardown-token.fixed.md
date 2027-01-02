- **Android:** guard finishing `MainActivity.onDestroy()` teardown with a
  process-wide current-activity token so a delayed destroy of a replaced
  activity cannot cancel the new activity's transfer job or clear staged
  `shared/` files (#1038).
