import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import path from 'node:path';

// Compute once at packaging time. Copying a release can preserve file lengths
// and timestamps while changing its runtime, or change timestamps alone.
export async function portableBuildId(root, files, launcher, version) {
  const hash = createHash('sha256').update(launcher).update('\0').update(version).update('\0');
  for (const file of [...files].sort()) {
    const content = createHash('sha256');
    for await (const chunk of createReadStream(file)) content.update(chunk);
    hash.update(path.relative(root, file).replaceAll(path.sep, '/')).update('\0').update(content.digest());
  }
  return hash.digest('hex').slice(0, 16);
}
