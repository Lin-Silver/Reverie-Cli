param([Parameter(Mandatory=$true, Position=0)][string]$LockPath)

$ErrorActionPreference = 'Stop'
$file = Get-Item -LiteralPath $LockPath -Force
if ($file.Name -cne '.rust-3.0.lock' -or $file.Directory.Name -cne 'memory' -or
    ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Expected an existing native Memory lock in the test project.'
}

# Let the native worker open the file and block on its byte-range lock. Denying
# sharing at open time would exercise an I/O error instead of pending Stop.
$sharing = [IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete
$stream = [IO.File]::Open($file.FullName, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, $sharing)
try {
    $stream.Lock(0, 1)
    [Console]::WriteLine('ACQUIRED')
    [Console]::Out.Flush()
    if ([Console]::ReadLine() -cne 'release') { throw 'Expected an explicit lock release.' }
    $stream.Unlock(0, 1)
} finally {
    $stream.Dispose()
}
