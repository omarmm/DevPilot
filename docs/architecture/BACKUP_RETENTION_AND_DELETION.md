# Backup Retention and Deletion Policy

Status: Implemented as the first Phase 3 action; manual desktop check pending.

Note on requirement 5: the classic app takes no lock while writing and writes `manifest.json` last. DevPilot therefore refuses a set without a manifest that changed in the last 5 minutes. This is a heuristic, not a lock.

## User requirement

Users must be able to manually delete old local safety backups from Backup & Migration to reclaim disk space.

## Scope

- Delete one explicitly selected backup at a time.
- No automatic cleanup, background retention policy, or bulk-delete action by default.
- Keep the backup inventory read-only until Phase 3 is implemented and verified.
- Do not delete the current/latest backup as part of an automatic rule. If the user deliberately selects the latest backup, require a stronger confirmation and clearly explain that it is the newest recovery point.
- Show the backup timestamp, full path, recorded file count, and manifest health in the confirmation.
- Refresh the inventory after a successful deletion and report failures without hiding the item.

## Safety requirements

1. Resolve the configured backup root and selected backup directory canonically.
2. The selected backup must be a direct child of the configured backup root; reject traversal, prefix collisions, and paths outside the root.
3. Reject symlinks for the backup root, selected backup directory, and all descendants. Do not follow symlinks during deletion.
4. Only delete a directory whose selected ID matches an inventory entry; never accept an arbitrary path from the UI.
5. Refuse deletion while a backup operation is writing to that directory.
6. Require an explicit destructive confirmation; no keyboard shortcut or single-click deletion.
7. Never delete unrelated files adjacent to the selected backup.
8. Preserve the configured backup root itself.
9. Log the result without logging secret file contents.
10. If the manifest is missing, invalid, unreadable, a symlink, or oversized, show a stronger warning and require the user to acknowledge that the contents could not be fully inventoried.

## Acceptance tests

- Deletes one valid older backup and leaves all sibling backups untouched.
- Rejects paths outside the root, traversal, prefix-collision paths, and symlinked directories/files.
- Rejects a selected ID that is not in the latest inventory.
- Handles missing, invalid, unreadable and oversized manifests with explicit warnings.
- Handles permission errors and partial deletion failures without reporting success.
- Latest-backup deletion requires the stronger confirmation.
- Inventory refresh reflects deletion; no automatic retention behavior occurs.
