#pragma once
#include <cstdint>
#include <utility>
#include <vector>

namespace weasel {

template <class Start, class Insert, class End, class Failed>
auto CommitComposition(Start&& start, Insert&& insert, End&& end, Failed&& failed) {
  auto result = start();
  if (failed(result))
    return result;
  result = insert();
  if (failed(result))
    return result;
  return end();
}

// Own the immutable associations of one asynchronous edit request. Deliberately
// independent of COM/IPC so lifetime and exact-once behavior can be tested.
template <class Context, class Response>
class PendingEditResponse {
 public:
  PendingEditResponse(Context context, Response response, std::uint64_t generation)
      : context_(std::move(context)), response_(std::move(response)),
        generation_(generation) {}

  template <class Apply>
  bool Consume(Apply&& apply) {
    if (consumed_ || response_.Empty())
      return false;
    consumed_ = true;
    auto context = std::move(context_);
    auto response = std::move(response_);
    std::forward<Apply>(apply)(context, std::move(response), generation_);
    return true;
  }

 private:
  Context context_;
  Response response_;
  const std::uint64_t generation_;
  bool consumed_ = false;
};

// Association state for actual live compositions, not a response FIFO. Ending
// an older context's composition must never clear a newer context's binding.
template <class Identity, class Context, class Composition>
class ContextCompositionBindings {
 public:
  Composition Get(const Identity& identity) const {
    for (const auto& entry : entries_)
      if (entry.identity == identity)
        return entry.composition;
    return {};
  }
  void Set(Identity identity, Context context, Composition composition) {
    for (auto& entry : entries_) {
      if (entry.identity == identity) {
        entry.context = std::move(context);
        entry.composition = std::move(composition);
        return;
      }
    }
    entries_.push_back({std::move(identity), std::move(context),
                        std::move(composition)});
  }
  void Remove(const Composition& expected) {
    for (auto it = entries_.begin(); it != entries_.end();) {
      if (it->composition == expected)
        it = entries_.erase(it);
      else
        ++it;
    }
  }
  void Clear() { entries_.clear(); }

 private:
  struct Entry { Identity identity; Context context; Composition composition; };
  std::vector<Entry> entries_;
};

}  // namespace weasel
