import EventKit
import Foundation

// Strictly read-only macOS EventKit adapter.
// Never creates, modifies, or deletes events, and excludes notes/attendees/location.
private let orisCalendarStore = EKEventStore()

private func calendarPermissionString() -> String {
    let status = EKEventStore.authorizationStatus(for: .event)
    if #available(macOS 14.0, *) {
        switch status {
        case .fullAccess:
            return "authorized"
        case .writeOnly:
            return "denied"
        case .denied:
            return "denied"
        case .restricted:
            return "restricted"
        case .notDetermined:
            return "not_determined"
        @unknown default:
            return "denied"
        }
    } else {
        switch status {
        case .authorized:
            return "authorized"
        case .denied:
            return "denied"
        case .restricted:
            return "restricted"
        case .notDetermined:
            return "not_determined"
        @unknown default:
            return "denied"
        }
    }
}

private func duplicateCString(_ text: String) -> UnsafeMutablePointer<CChar>? {
    return strdup(text)
}

@_cdecl("oris_calendar_permission")
public func orisCalendarPermission() -> UnsafeMutablePointer<CChar>? {
    let status = calendarPermissionString()
    let payload: [String: Any] = ["status": status]
    guard let data = try? JSONSerialization.data(withJSONObject: payload),
          let text = String(data: data, encoding: .utf8) else {
        return duplicateCString("{\"status\":\"denied\"}")
    }
    return duplicateCString(text)
}

@_cdecl("oris_request_calendar_permission")
public func orisRequestCalendarPermission() {
    if #available(macOS 14.0, *) {
        orisCalendarStore.requestFullAccessToEvents { _, _ in }
    } else {
        orisCalendarStore.requestAccess(to: .event) { _, _ in }
    }
}

@_cdecl("oris_calendar_today_events")
public func orisCalendarTodayEvents() -> UnsafeMutablePointer<CChar>? {
    guard calendarPermissionString() == "authorized" else {
        return duplicateCString("[]")
    }
    let cal = Calendar.current
    let now = Date()
    let startOfDay = cal.startOfDay(for: now)
    guard let endOfDay = cal.date(byAdding: .day, value: 1, to: startOfDay) else {
        return duplicateCString("[]")
    }
    let predicate = orisCalendarStore.predicateForEvents(
        withStart: startOfDay,
        end: endOfDay,
        calendars: nil
    )
    let events = orisCalendarStore.events(matching: predicate)
        .sorted { $0.startDate < $1.startDate }
    let nowMs = Int64(now.timeIntervalSince1970 * 1000.0)
    var items: [[String: Any]] = []
    items.reserveCapacity(min(events.count, 64))
    for event in events.prefix(64) {
        let startMs = Int64(event.startDate.timeIntervalSince1970 * 1000.0)
        let endMs = Int64(event.endDate.timeIntervalSince1970 * 1000.0)
        let title = (event.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        if title.isEmpty { continue }
        let allDay = event.isAllDay
        let inProgress = !allDay && startMs <= nowMs && nowMs < endMs
        let id = event.eventIdentifier ?? "\(startMs)-\(title.prefix(24))"
        items.append([
            "id": String(id.prefix(128)),
            "title": String(title.prefix(160)),
            "start_ms": startMs,
            "end_ms": endMs,
            "all_day": allDay,
            "in_progress": inProgress,
            "calendar": String((event.calendar?.title ?? "").prefix(80)),
        ])
    }
    guard let data = try? JSONSerialization.data(withJSONObject: items),
          let text = String(data: data, encoding: .utf8) else {
        return duplicateCString("[]")
    }
    return duplicateCString(text)
}
