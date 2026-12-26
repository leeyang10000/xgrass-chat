import Foundation

/// Dynamic JSON value used for protocol payloads that evolve additively.
/// Mirrors the tolerant parsing of Android's `JsonObject` helpers.
enum JSONValue: Codable, Equatable, Hashable, ExpressibleByStringLiteral, ExpressibleByBooleanLiteral,
    ExpressibleByIntegerLiteral, ExpressibleByFloatLiteral, ExpressibleByDictionaryLiteral,
    ExpressibleByArrayLiteral, ExpressibleByNilLiteral {
    case object([String: JSONValue])
    case array([JSONValue])
    case string(String)
    case number(Double)
    case bool(Bool)
    case null

    init(stringLiteral value: String) { self = .string(value) }
    init(booleanLiteral value: Bool) { self = .bool(value) }
    init(integerLiteral value: Int) { self = .number(Double(value)) }
    init(floatLiteral value: Double) { self = .number(value) }
    init(nilLiteral: ()) { self = .null }
    init(dictionaryLiteral elements: (String, JSONValue)...) {
        var result: [String: JSONValue] = [:]
        for (key, value) in elements { result[key] = value }
        self = .object(result)
    }
    init(arrayLiteral elements: JSONValue...) { self = .array(elements) }

    init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if container.decodeNil() {
            self = .null
        } else if let value = try? container.decode(Bool.self) {
            self = .bool(value)
        } else if let value = try? container.decode(Double.self) {
            self = .number(value)
        } else if let value = try? container.decode(String.self) {
            self = .string(value)
        } else if let value = try? container.decode([JSONValue].self) {
            self = .array(value)
        } else if let value = try? container.decode([String: JSONValue].self) {
            self = .object(value)
        } else {
            throw DecodingError.dataCorruptedError(in: container, debugDescription: "unsupported JSON value")
        }
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .object(let value): try container.encode(value)
        case .array(let value): try container.encode(value)
        case .string(let value): try container.encode(value)
        case .number(let value):
            if value.rounded() == value, abs(value) < 9_007_199_254_740_992 {
                try container.encode(Int64(value))
            } else {
                try container.encode(value)
            }
        case .bool(let value): try container.encode(value)
        case .null: try container.encodeNil()
        }
    }

    static func parse(_ data: Data) -> JSONValue? {
        try? JSONDecoder().decode(JSONValue.self, from: data)
    }

    static func parse(_ text: String) -> JSONValue? {
        parse(Data(text.utf8))
    }

    func data(pretty: Bool = false) -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = pretty ? [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes] : [.withoutEscapingSlashes]
        return (try? encoder.encode(self)) ?? Data("null".utf8)
    }

    func text(pretty: Bool = false) -> String {
        String(data: data(pretty: pretty), encoding: .utf8) ?? "null"
    }

    var objectValue: [String: JSONValue]? {
        if case .object(let value) = self { return value }
        return nil
    }
    var arrayValue: [JSONValue]? {
        if case .array(let value) = self { return value }
        return nil
    }
    var stringValue: String? {
        if case .string(let value) = self { return value }
        return nil
    }
    var doubleValue: Double? {
        switch self {
        case .number(let value): return value
        case .string(let value): return Double(value)
        default: return nil
        }
    }
    var intValue: Int? { doubleValue.map { Int($0) } }
    var boolValue: Bool? {
        switch self {
        case .bool(let value): return value
        case .number(let value): return value != 0
        case .string(let value): return value == "true" || value == "1"
        default: return nil
        }
    }
    var stringArray: [String] {
        arrayValue?.compactMap { $0.stringValue } ?? []
    }
    var isNull: Bool { if case .null = self { return true }; return false }
    var exists: Bool { !isNull }

    subscript(key: String) -> JSONValue {
        get { objectValue?[key] ?? .null }
        set {
            if case .object(var value) = self {
                value[key] = newValue
                self = .object(value)
            }
        }
    }

    subscript(index: Int) -> JSONValue {
        guard case .array(let value) = self, value.indices.contains(index) else { return .null }
        return value[index]
    }

    mutating func set(_ key: String, _ value: JSONValue) {
        guard case .object(var object) = self else {
            self = .object([key: value])
            return
        }
        object[key] = value
        self = .object(object)
    }

    mutating func remove(_ key: String) {
        guard case .object(var object) = self else { return }
        object.removeValue(forKey: key)
        self = .object(object)
    }

    func has(_ key: String) -> Bool {
        objectValue?[key] != nil
    }

    // Parsing helpers mirroring Android data/Json.kt.
    func str(_ key: String, _ fallback: String = "") -> String { self[key].stringValue ?? fallback }
    func strOrNull(_ key: String) -> String? { self[key].stringValue }
    func bool(_ key: String, _ fallback: Bool = false) -> Bool { self[key].boolValue ?? fallback }
    func int(_ key: String, _ fallback: Int = 0) -> Int { self[key].intValue ?? fallback }
    func intOrNull(_ key: String) -> Int? { self[key].intValue }
    func long(_ key: String, _ fallback: Int64 = 0) -> Int64 { Int64(self[key].doubleValue ?? Double(fallback)) }
    func longOrNull(_ key: String) -> Int64? { self[key].doubleValue.map { Int64($0) } }
    func doubleOrNull(_ key: String) -> Double? { self[key].doubleValue }
    func obj(_ key: String) -> JSONValue? {
        if case .object = self[key] { return self[key] }
        return nil
    }
    func arr(_ key: String) -> [JSONValue] { self[key].arrayValue ?? [] }
    func objects(_ key: String) -> [JSONValue] { arr(key).filter { if case .object = $0 { return true }; return false } }
    func strList(_ key: String) -> [String] { self[key].stringArray }

    static func obj(_ pairs: [(String, JSONValue)]) -> JSONValue {
        var result: [String: JSONValue] = [:]
        for (key, value) in pairs { result[key] = value }
        return .object(result)
    }
}

extension Dictionary where Key == String, Value == JSONValue {
    var json: JSONValue { .object(self) }
}
