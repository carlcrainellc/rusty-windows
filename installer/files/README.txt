Rusty for Windows (early test build)
===================================

Session Router plus a Windows service (Rusty) that runs it and puts your
network settings back when it stops or crashes. "rusty-ctl map" sends your
traffic through a Session Router exit.

Use it (admin PowerShell)
-------------------------
   cd C:\Rusty
   sc.exe start RustySessionRouter
   .\rusty-ctl.exe status
   .\rusty-ctl.exe map <exit>.sesh --full
   .\rusty-ctl.exe exits        (shows "session to exit: live")
   .\rusty-ctl.exe unmap <exit>.sesh   (or just unmap, for every exit)
   .\rusty-ctl.exe stop         (stops the service)
   .\rusty-ctl.exe restart      (stop, start, wait until the router answers)

The person who installed Rusty can run  rusty-ctl.exe status|stop|restart
and sc.exe start RustySessionRouter without admin rights. Setup allows only
that: start, stop and query this one service. Other everyday accounts on
this PC can't start, stop or even query it. Only administrators can change
the service or the files in C:\Rusty (the folder is read-only for everyone
else). The allowed accounts are listed in C:\Rusty\service-users.txt; to
add one, from an administrator PowerShell:
   cd C:\Rusty
   .\rusty-service.exe grant-user-control --user NAME

The router's control port (127.0.0.1:1190) trusts every program on this PC,
as before: any user here can map or unmap an exit or stop the router through
it. Don't use Rusty on a PC shared with people you don't trust.

If the exit only lets in known clients, give its operator this PC's address
from my-client-address.txt. Never share client.key.

Update: run the new setup. It stops the service, replaces the program
files and keeps client.key.

Things to know
--------------
- Turn off other VPNs first. rusty-ctl map refuses while another VPN carries
  your traffic (".\rusty-ctl.exe preflight" runs the same check).
- map waits up to 45 s for the session to the exit before routing anything
  through it, and gives up (changing nothing) if the exit doesn't answer.
- The service unmaps an exit that doesn't come up within 90 s, one that stops
  answering for 30 s, and any exit while another VPN takes over the traffic.
- With an exit mapped, IPv6 is turned off on all adapters except sr-tun0; it
  comes back on unmap, stop, or after a crash.
- If something maps a full-tunnel exit without waiting (--wait 0, or another
  program) and it isn't connected yet, websites won't load by name.
  "rusty-ctl status" says "exit routes: blocked"; unmap it, or stop the
  service, and they work again.
- ".\rusty-ctl.exe restart" is the quick fix when the router seems stuck. It
  unmaps any exit (the stop puts your DNS and routes back); map it again after.
- ".\rusty-ctl.exe stop" (or "sc.exe stop RustySessionRouter") stops the
  service and puts your old DNS servers and routes back.
- Logs: rusty-service.log and session-router.log in C:\Rusty.

Licenses: GPL-3.0-or-later (see LICENSE); wintun.dll is from wintun.net,
see wintun-LICENSE.txt. Source: the repository this release came from.

Uninstall (admin PowerShell)
----------------------------
   cd C:\Rusty
   .\rusty-ctl.exe stop
   .\rusty-service.exe uninstall      (removes both services)
   cd \
   Remove-Item C:\Rusty -Recurse

If the folder is already gone: sc.exe delete RustySessionRouter and
sc.exe delete RustyNetRestore. Deleting the folder alone leaves both
services registered.
