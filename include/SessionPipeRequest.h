#pragma once
#include <windows.h>
namespace weasel {
// One production error boundary shared with session recovery tests. A failed
// or uncertain transaction must never leave an old session routable after a
// later reconnect. This does not replay the request or recover a lost commit.
template <class Channel, class Request>
DWORD TrySessionPipeRequest(Channel& channel, UINT& session_id,
                            Request& request, bool management = false,
                            bool preserve_response = false) {
  try { return channel.Transact(request, management, preserve_response); }
  catch (DWORD) {
    session_id = 0;
    channel.Disconnect();
    return 0;
  }
}
}  // namespace weasel
