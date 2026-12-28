# Sends real key presses to one process. Reads one SendKeys string per line and answers
# "sent" or "skipped". "hotkey <modifiers> <key>" answers "free" or "taken".
param([Parameter(Mandatory)][int]$TargetPid)

Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System; using System.Runtime.InteropServices;
public class Native {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
  [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr window, int id, uint modifiers, uint key);
  [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr window, int id);
}
'@

function Test-InFront {
  $process = 0
  [void][Native]::GetWindowThreadProcessId([Native]::GetForegroundWindow(), [ref]$process)
  $process -eq $TargetPid
}

function Set-InFront {
  $window = (Get-Process -Id $TargetPid).MainWindowHandle
  # Windows sometimes refuses at first, for example while another program is starting.
  for ($attempt = 0; $attempt -lt 10 -and -not (Test-InFront); $attempt++) {
    # A focus change is only allowed right after input, so press a key nobody uses (F24).
    [Native]::keybd_event(0x87, 0, 0, [UIntPtr]::Zero)
    [Native]::keybd_event(0x87, 0, 2, [UIntPtr]::Zero)
    [void][Native]::SetForegroundWindow($window)
    Start-Sleep -Milliseconds 200
  }
}

while ($null -ne ($line = [Console]::In.ReadLine())) {
  if ($line -match '^hotkey (\d+) (\d+)$') {
    $free = [Native]::RegisterHotKey([IntPtr]::Zero, 1, [uint32]$Matches[1], [uint32]$Matches[2])
    if ($free) { [void][Native]::UnregisterHotKey([IntPtr]::Zero, 1) }
    [Console]::Out.WriteLine($(if ($free) { 'free' } else { 'taken' }))
    continue
  }
  if (-not (Test-InFront)) { Set-InFront }
  # Never type into another program.
  if (Test-InFront) {
    [System.Windows.Forms.SendKeys]::SendWait($line)
    [Console]::Out.WriteLine('sent')
  } else {
    [Console]::Out.WriteLine('skipped')
  }
}
