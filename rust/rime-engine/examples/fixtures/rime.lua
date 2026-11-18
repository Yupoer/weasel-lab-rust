function rust_probe(input, segment)
    if input == "18" then
        local candidate = Candidate("rust_probe", segment.start, segment._end, "巴", "fixture Lua")
        candidate.preedit = "ㄅㄚ"
        yield(candidate)
    end
end
