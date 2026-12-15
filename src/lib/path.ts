/** Last path component of a POSIX or Windows path, or null when empty. */
export function folderName(p: string): string | null {
  const parts = p.split(/[/\\]/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : null;
}
