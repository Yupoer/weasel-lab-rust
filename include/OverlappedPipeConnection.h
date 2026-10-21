#pragma once
#include <PipeChannel.h>
#include <CancellablePipeIo.h>
#include <DeadlinePipeIo.h>
#include <PipeFrame.h>
#include <cstring>

namespace weasel {

template <typename Msg, typename Res>
class OverlappedPipeConnection : public PipeChannel<Msg, Res> {
  using Base = PipeChannel<Msg, Res>;

 public:
  using ShutdownDeadline = PipeDeadline<>;
  // stop remains alive until the listener and every owned worker are joined.
  OverlappedPipeConnection(HANDLE accepted, HANDLE stop, std::wstring&& name)
      : Base(std::move(name)), stop_(stop) {
    this->hpipe = accepted;
  }
  Res Receive() {
    this->ClearBufferStream();
    std::memset(this->buffer.get(), 0, this->buff_size);
    request_body_ = false;
    Res message{};
    auto result = CancellablePipeIo<>::Read(this->hpipe, stop_, &message,
                                           static_cast<DWORD>(sizeof(message)));
    if (result.error != ERROR_SUCCESS && result.error != ERROR_MORE_DATA)
      throw result.error;
    if (result.bytes != sizeof(message)) throw DWORD(ERROR_INVALID_DATA);
    if (result.error == ERROR_MORE_DATA) {
      std::memset(this->buffer.get(), 0, this->buff_size);
      result = CancellablePipeIo<>::Read(this->hpipe, stop_, this->buffer.get(),
                                        static_cast<DWORD>(this->buff_size - sizeof(Res)));
      if (result.error != ERROR_SUCCESS) throw result.error;
      if (!ValidPipeBody(this->buffer.get(), result.bytes, this->buff_size - sizeof(Res)))
        throw DWORD(ERROR_INVALID_DATA);
      request_body_ = true;
    }
    this->has_body = false;
    return message;
  }
  bool HasRequestBody() const { return request_body_; }
  bool WaitForPeerReceipt(DWORD grace_ms) {
    ShutdownDeadline deadline(grace_ms);
    return WaitForPeerReceipt(deadline);
  }
  bool WaitForPeerReceipt(ShutdownDeadline& deadline) {
    // A compliant synchronous peer closes after receiving the shutdown DWORD;
    // older clients can instead send a next request. Never apply that request.
    Res next{};
    const auto result = DeadlinePipeIo<>::Read(this->hpipe, stop_, deadline, &next, sizeof(next));
    return result.error == ERROR_BROKEN_PIPE || result.error == ERROR_NO_DATA ||
           result.error == ERROR_SUCCESS || result.error == ERROR_MORE_DATA;
  }
  void Respond(Msg response) {
    const DWORD size = PrepareResponse(response);
    const auto result = CancellablePipeIo<>::Write(this->hpipe, stop_,
                                                  this->buffer.get(), size);
    this->ClearBufferStream();
    if (result.error != ERROR_SUCCESS) throw result.error;
    if (result.bytes != size) throw DWORD(ERROR_WRITE_FAULT);
    // Do not FlushFileBuffers: it has no overlapped cancellation contract and
    // waits for a stalled peer. The next Receive observes client closure.
    // There is no reconnect, replay, or new request after a stopped write.
  }
  void Respond(Msg response, ShutdownDeadline& deadline) {
    const DWORD size = PrepareResponse(response);
    const auto result = DeadlinePipeIo<>::Write(this->hpipe, stop_, deadline,
                                                this->buffer.get(), size);
    this->ClearBufferStream();
    if (result.error != ERROR_SUCCESS) throw result.error;
    if (result.bytes != size) throw DWORD(ERROR_WRITE_FAULT);
  }

 private:
  DWORD PrepareResponse(Msg response) {
    if (this->has_body && (!this->write_stream || !*this->write_stream ||
        !ValidPipeBody(this->SendBuffer(), this->buff_size - sizeof(Msg),
                        this->buff_size - sizeof(Msg)))) {
      this->ClearBufferStream();
      throw DWORD(ERROR_INVALID_DATA);
    }
    *reinterpret_cast<Msg*>(this->buffer.get()) = response;
    return static_cast<DWORD>(this->has_body ? this->buff_size : sizeof(Msg));
  }
  HANDLE stop_;
  bool request_body_ = false;
};

}  // namespace weasel
