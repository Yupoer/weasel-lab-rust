#pragma once
#include <PipeChannel.h>
#include <CancellablePipeIo.h>
#include <cstring>

namespace weasel {

template <typename Msg, typename Res>
class OverlappedPipeConnection : public PipeChannel<Msg, Res> {
  using Base = PipeChannel<Msg, Res>;

 public:
  // stop remains alive until the listener and every owned worker are joined.
  OverlappedPipeConnection(HANDLE accepted, HANDLE stop, std::wstring&& name)
      : Base(std::move(name)), stop_(stop) {
    this->hpipe = accepted;
  }
  Res Receive() {
    Res message{};
    auto result = CancellablePipeIo<>::Read(this->hpipe, stop_, &message,
                                           static_cast<DWORD>(sizeof(message)));
    if (result.error != ERROR_SUCCESS && result.error != ERROR_MORE_DATA)
      throw result.error;
    if (result.bytes != sizeof(message)) throw DWORD(ERROR_INVALID_DATA);
    if (result.error == ERROR_MORE_DATA) {
      std::memset(this->buffer.get(), 0, this->buff_size);
      result = CancellablePipeIo<>::Read(this->hpipe, stop_, this->buffer.get(),
                                        static_cast<DWORD>(this->buff_size));
      if (result.error != ERROR_SUCCESS) throw result.error;
    }
    this->has_body = false;
    return message;
  }
  void Respond(Msg response) {
    *reinterpret_cast<Msg*>(this->buffer.get()) = response;
    const DWORD size = static_cast<DWORD>(this->has_body ? this->buff_size
                                                       : sizeof(response));
    const auto result = CancellablePipeIo<>::Write(this->hpipe, stop_,
                                                  this->buffer.get(), size);
    this->ClearBufferStream();
    if (result.error != ERROR_SUCCESS) throw result.error;
    if (result.bytes != size) throw DWORD(ERROR_WRITE_FAULT);
    // Do not FlushFileBuffers: it has no overlapped cancellation contract and
    // waits for a stalled peer. The next Receive observes client closure.
    // There is no reconnect, replay, or new request after a stopped write.
  }

 private:
  HANDLE stop_;
};

}  // namespace weasel
