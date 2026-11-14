export function backupUnavailable(embedded: boolean) {
  return embedded
    ? "Built-in backups require a locally stored master key."
    : "Manage backups on your PostgreSQL server.";
}
