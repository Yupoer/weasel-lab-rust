#pragma once
#include <windows.h>
namespace weasel {
template <class Connection, class Response>
bool SendShutdownReply(Connection& connection, Response response, DWORD grace_ms) {
  typename Connection::ShutdownDeadline deadline(grace_ms);
  connection.Respond(response, deadline);
  // The caller must request global stop only after this returns (or throws).
  return connection.WaitForPeerReceipt(deadline);
}
}  // namespace weasel
