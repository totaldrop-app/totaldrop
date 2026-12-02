- **Core:** Retries transient destination probe unlink and empty created
  directory removal failures briefly so Windows antivirus, indexing, or
  delete-pending locks do not abort healthy receives or leave empty
  folders behind (#92).
