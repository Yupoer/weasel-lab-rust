#pragma once
#include <PipeChannel.h>
#include <DeadlinePipeIo.h>
#include <PipeFrame.h>
#include <PipeResponseData.h>

namespace weasel {
enum class PipeRequestOutcome { not_sent, completed, uncertain };

// Budgets are explicit, reviewable policy. Cold session/deployment requests
// get a separate budget; these values still need real TSF/cold-load validation.
struct PipeClientBudgets {
  DWORD connect = 1500;
  DWORD request = 1500;
  DWORD management = 30000;
  DWORD cooldown = 2000;
};

template <typename Msg, typename Res = DWORD, class Api = Win32DeadlinePipeIo>
class BoundedPipeClient : public PipeChannel<Msg, Res> {
  using Base = PipeChannel<Msg, Res>;
 public:
  explicit BoundedPipeClient(std::wstring&& name, PipeClientBudgets budgets = {})
      : Base(std::move(name)), budgets_(budgets) {}
  ~BoundedPipeClient() { Disconnect(); }
  bool Connect() {
    PipeDeadline<Api> deadline(budgets_.connect, callback_end_);
    try { Ensure(deadline); return true; } catch (DWORD) { Disconnect(); return false; }
  }
  void Disconnect() {
    if (this->hpipe != INVALID_HANDLE_VALUE) Api::Close(this->hpipe);
    this->hpipe = INVALID_HANDLE_VALUE;
    this->ClearBufferStream();
    received_body_ = false;
  }
  PipeRequestOutcome Outcome() const { return outcome_; }
  ULONGLONG PushRequestBudget(DWORD duration) {
    const auto previous = callback_end_;
    callback_end_ = (std::min)(callback_end_, Api::Now() + duration);
    return previous;
  }
  void RestoreRequestBudget(ULONGLONG previous) { callback_end_ = previous; }
  PipeResponseData TakeResponseData() {
    auto owned = std::move(response_);
    response_ = PipeResponseData{};
    return owned;
  }
  Res Transact(Msg& message, bool management = false, bool preserve_response = false) {
    outcome_ = PipeRequestOutcome::not_sent;
    received_body_ = false;
    PipeDeadline<Api> deadline(management ? budgets_.management : budgets_.request,
                               callback_end_);
    try {
      Ensure(deadline);
      if (this->has_body && (!this->write_stream || !*this->write_stream ||
          !ValidPipeBody(this->SendBuffer(), this->buff_size - sizeof(Msg),
                          this->buff_size - sizeof(Msg)))) throw DWORD(ERROR_INVALID_DATA);
      *reinterpret_cast<Msg*>(this->buffer.get()) = message;
      const DWORD size = static_cast<DWORD>(this->has_body ? this->buff_size : sizeof(Msg));
      if (!deadline.Remaining()) throw DWORD(ERROR_TIMEOUT);
      const auto written = DeadlinePipeIo<Api>::Run(this->hpipe, nullptr, deadline,
          [&](OVERLAPPED* operation, DWORD* count) {
            // Only the actual single Write call changes classification. If
            // deadline/event setup expires first, no mutation was submitted.
            outcome_ = PipeRequestOutcome::uncertain;
            return Api::Write(this->hpipe, this->buffer.get(), size, count, operation);
          });
      this->ClearBufferStream();
      if (written.error != ERROR_SUCCESS) throw written.error;
      if (written.bytes != size) throw DWORD(ERROR_WRITE_FAULT);
      Res response{};
      auto read = DeadlinePipeIo<Api>::Read(this->hpipe, nullptr, deadline, &response, sizeof(response));
      if (read.error != ERROR_SUCCESS && read.error != ERROR_MORE_DATA) throw read.error;
      if (read.bytes != sizeof(response)) throw DWORD(ERROR_INVALID_DATA);
      std::memset(this->buffer.get(), 0, this->buff_size);
      DWORD body_bytes = 0;
      if (read.error == ERROR_MORE_DATA) {
        // The fixed response header was consumed separately. Limit the body
        // to the remaining wire capacity, rather than accepting an extra header.
        read = DeadlinePipeIo<Api>::Read(this->hpipe, nullptr, deadline, this->buffer.get(),
                                          static_cast<DWORD>(this->buff_size - sizeof(Res)));
        if (read.error != ERROR_SUCCESS) throw read.error;
        if (!ValidPipeBody(this->buffer.get(), read.bytes, this->buff_size - sizeof(Res)))
          throw DWORD(ERROR_INVALID_DATA);
        received_body_ = true;
        body_bytes = read.bytes;
      }
      // Replace only after a complete validated reply. Control requests and
      // failures never erase a previous acknowledged packet awaiting its owner.
      if (!preserve_response) response_ = PipeResponseData(this->buffer.get(), body_bytes);
      outcome_ = PipeRequestOutcome::completed;
      return response;
    } catch (...) {
      if (outcome_ == PipeRequestOutcome::uncertain)
        retry_after_ = Api::Now() + budgets_.cooldown;
      Disconnect();
      std::memset(this->buffer.get(), 0, this->buff_size);
      throw;
    }
  }
  template <typename Handler>
  bool HandleResponseData(const Handler& handler) {
    return response_.Read(handler);
  }
 private:
  void Ensure(PipeDeadline<Api>& deadline) {
    // Do not turn the same failed key callback's reconnect/session path into
    // another long wait. Later user actions may open a new session after backoff.
    if (Api::Now() < retry_after_) throw DWORD(ERROR_RETRY);
    if (this->hpipe != INVALID_HANDLE_VALUE) return;
    while (deadline.Remaining()) {
      HANDLE pipe = Api::Open(this->pname.c_str());
      if (pipe != INVALID_HANDLE_VALUE) {
        if (!Api::MessageMode(pipe)) {
          const DWORD error = Api::Error(); Api::Close(pipe); throw error;
        }
        this->hpipe = pipe;
        return;
      }
      const DWORD error = Api::Error();
      if (error != ERROR_PIPE_BUSY) throw error;
      const DWORD remaining = deadline.Remaining();
      if (!remaining) throw DWORD(ERROR_TIMEOUT);
      if (!Api::BusyWait(this->pname.c_str(), remaining)) {
        const DWORD wait_error = Api::Error();
        throw DWORD(wait_error == ERROR_SEM_TIMEOUT ? ERROR_TIMEOUT : wait_error);
      }
    }
    throw DWORD(ERROR_TIMEOUT);
  }
  PipeClientBudgets budgets_;
  PipeRequestOutcome outcome_ = PipeRequestOutcome::not_sent;
  bool received_body_ = false;
  ULONGLONG retry_after_ = 0;
  ULONGLONG callback_end_ = ~ULONGLONG{0};
  PipeResponseData response_;
};
}  // namespace weasel
