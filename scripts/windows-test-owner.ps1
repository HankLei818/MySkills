# Elevated hosted runners can give new files to BUILTIN\Administrators.
# Exercise the desktop's strict per-user ownership checks with the default
# owner a normal desktop session uses. Do not change any existing file ACL.
$ErrorActionPreference = "Stop"
$rights = [Security.Principal.TokenAccessLevels]::Query -bor [Security.Principal.TokenAccessLevels]::AdjustDefault
$identity = [Security.Principal.WindowsIdentity]::GetCurrent($rights)
try {
    if ($identity.Owner -ne $identity.User) {
        Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class TestFileOwner {
    [DllImport("advapi32.dll", SetLastError = true)]
    public static extern bool SetTokenInformation(IntPtr token, int kind, ref IntPtr owner, int size);
}
'@
        $sid = [byte[]]::new($identity.User.BinaryLength)
        $identity.User.GetBinaryForm($sid, 0)
        $pinned = [Runtime.InteropServices.GCHandle]::Alloc($sid, [Runtime.InteropServices.GCHandleType]::Pinned)
        try {
            $pointer = $pinned.AddrOfPinnedObject()
            # TokenOwner (4) takes a TOKEN_OWNER containing one SID pointer.
            if (-not [TestFileOwner]::SetTokenInformation($identity.Token, 4, [ref]$pointer, [IntPtr]::Size)) {
                throw [ComponentModel.Win32Exception]::new([Runtime.InteropServices.Marshal]::GetLastWin32Error())
            }
        } finally { $pinned.Free() }
    }
    $probe = [IO.Path]::GetTempFileName()
    try {
        if ((Get-Acl -LiteralPath $probe).GetOwner([Security.Principal.SecurityIdentifier]) -ne $identity.User) {
            throw "The test workspace must create files owned by the current user."
        }
    } finally { Remove-Item -LiteralPath $probe }
} finally { $identity.Dispose() }
