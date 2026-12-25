import ActivityKit
import CCCCCompanionCore
import CCCCCompanionUI
import SwiftUI
import WidgetKit

struct NeedsYouTimelineEntry: TimelineEntry {
    let date: Date
    let snapshot: CompanionWidgetSnapshot
}

struct NeedsYouTimelineProvider: TimelineProvider {
    func placeholder(in context: Context) -> NeedsYouTimelineEntry {
        NeedsYouTimelineEntry(date: Date(), snapshot: .placeholder)
    }

    func getSnapshot(in context: Context, completion: @escaping (NeedsYouTimelineEntry) -> Void) {
        let snapshot = SharedSnapshotBridge.load() ?? .placeholder
        completion(NeedsYouTimelineEntry(date: Date(), snapshot: snapshot))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<NeedsYouTimelineEntry>) -> Void) {
        let snapshot = SharedSnapshotBridge.load() ?? .placeholder
        let now = Date()
        let entry = NeedsYouTimelineEntry(date: now, snapshot: snapshot)
        let nextRefresh = Calendar.current.date(byAdding: .minute, value: 15, to: now)
            ?? now.addingTimeInterval(900)
        completion(Timeline(entries: [entry], policy: .after(nextRefresh)))
    }
}

struct NeedsYouStatusWidget: Widget {
    let kind = "io.cccc.companion.needsyou.widget"

    var body: some WidgetConfiguration {
        StaticConfiguration(kind: kind, provider: NeedsYouTimelineProvider()) { entry in
            NeedsYouWidgetEntryContainer(entry: entry)
                .containerBackground(for: .widget) {
                    CompanionTheme.elevatedSurface
                }
        }
        .configurationDisplayName("Needs you")
        .description("Cross-host waiting count and top pending actions.")
        .supportedFamilies([.systemSmall, .systemMedium, .accessoryRectangular])
    }
}

private struct NeedsYouWidgetEntryContainer: View {
    @Environment(\.widgetFamily) private var family
    let entry: NeedsYouTimelineEntry

    var body: some View {
        switch family {
        case .accessoryRectangular:
            VStack(alignment: .leading, spacing: 2) {
                Text("CCCC · \(entry.snapshot.totalNeedsYouCount) waiting")
                    .font(.caption.weight(.semibold))
                Text(entry.snapshot.topItems.first?.summary ?? "All clear")
                    .font(.caption2)
                    .lineLimit(2)
            }
        case .systemSmall:
            NeedsYouWidgetContentView(snapshot: entry.snapshot, isCompact: true)
        default:
            NeedsYouWidgetContentView(snapshot: entry.snapshot, isCompact: false)
        }
    }
}

struct NeedsYouLiveActivityWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: NeedsYouActivityAttributes.self) { context in
            NeedsYouLiveActivityLockScreenView(state: context.state)
                .activityBackgroundTint(CompanionTheme.elevatedSurface)
                .activitySystemActionForegroundColor(CompanionTheme.inkPrimary)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    Text(context.state.leadHostName)
                        .font(.caption.weight(.semibold))
                }
                DynamicIslandExpandedRegion(.trailing) {
                    Text("\(context.state.totalNeedsYouCount) waiting")
                        .font(.caption.weight(.bold).monospacedDigit())
                }
                DynamicIslandExpandedRegion(.bottom) {
                    Text(context.state.leadSummary)
                        .font(.caption)
                        .lineLimit(2)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            } compactLeading: {
                Image(systemName: "checkmark.shield")
                    .font(.caption2.weight(.semibold))
            } compactTrailing: {
                Text("\(context.state.totalNeedsYouCount)")
                    .font(.caption2.weight(.bold).monospacedDigit())
            } minimal: {
                Text("\(context.state.totalNeedsYouCount)")
                    .font(.caption2.weight(.bold).monospacedDigit())
            }
        }
    }
}

@main
struct CCCCCompanionWidgetBundle: WidgetBundle {
    var body: some Widget {
        NeedsYouStatusWidget()
        NeedsYouLiveActivityWidget()
    }
}
