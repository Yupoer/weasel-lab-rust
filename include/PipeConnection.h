#pragma once
#include <PipeChannel.h>
#include <utility>

namespace weasel {

// One accepted connection owns its handle and all receive/response packet state.
// The listening channel must never be used as a worker's packet buffer.
template <typename _TyMsg, typename _TyRes>
class PipeConnection : public PipeChannel<_TyMsg, _TyRes> {
 public:
  using Base = PipeChannel<_TyMsg, _TyRes>;
  using Msg = typename Base::Msg;
  using Res = typename Base::Res;

  PipeConnection(HANDLE accepted, std::wstring&& name)
      : Base(std::move(name)) {
    this->hpipe = accepted;
  }

  Res Receive() {
    Res message{};
    this->_Receive(this->hpipe, &message, sizeof(message));
    return message;
  }

  void Respond(Msg response) {
    this->_Send(this->hpipe, response, false);
  }
};

}  // namespace weasel
