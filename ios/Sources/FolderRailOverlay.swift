// SPDX-License-Identifier: GPL-3.0-or-later
import SwiftUI

struct FolderRailOverlay: View {
    @EnvironmentObject private var model: LibraryModel
    let newFolder: () -> Void
    let sync: () -> Void
    let editFolder: (FolderInfo) -> Void
    var body: some View {
        VStack(spacing: 14) {
            ScrollView(showsIndicators: false) {
                VStack(spacing: 14) {
                    tile(badge: "All", color: .blue,
                         selected: model.selectedFolder == nil) { model.select(nil) }
                        .accessibilityLabel("All Notes")
                    if !model.folders.isEmpty {
                        FolderBadgeList(
                            folders: model.folders, selected: model.selectedFolder,
                            select: { model.select($0) }, edit: editFolder,
                            move: { path, offset in
                                Task { await model.moveFolder(path, by: offset) }
                            },
                            reorder: { source, target, after in
                                Task { await model.reorderFolder(source, relativeTo: target, after: after) }
                            }
                        )
                        .frame(width: 48, height: CGFloat(model.folders.count * 62 - 14))
                    }
                    Button(action: newFolder) {
                        Image(systemName: "plus").font(.title2)
                            .frame(width: 24, height: 24)
                    }
                    .buttonStyle(.glass)
                    .buttonBorderShape(.circle)
                    .controlSize(.large)
                    .accessibilityLabel("New folder")
                }
                .padding(.vertical, 8)
                .frame(maxWidth: .infinity)
            }
            Divider().padding(.horizontal, 12)
            Menu {
                Button("Sync Now", systemImage: "arrow.clockwise") {
                    Task { await model.sync(.synchronize) }
                }.disabled(model.busy || !model.unlocked)
                Button("Sync Settings", systemImage: "gearshape", action: sync)
            } label: {
                SyncReloadIcon(active: model.syncing)
                    .font(.title3)
                    .frame(width: 24, height: 24)
            }
            .buttonStyle(.glass)
            .buttonBorderShape(.circle)
            .controlSize(.large)
            .accessibilityLabel("Sync")
            .accessibilityValue(model.busy ? "Operation running" : model.unlocked ? "Ready" : "Setup or unlock required")
        }
        .padding(.top, 8).padding(.bottom, 8)
        .frame(width: 76)
        .controlGlass(radius: 28)
        .padding(.leading, 8).padding(.vertical, 8)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape) { model.railOpen = false }
    }

    private func tile(badge: String, color: Color,
                      selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            tileLabel(badge: badge, color: color, selected: selected)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? [.isSelected] : [])
    }

    private func tileLabel(badge: String, color: Color, selected: Bool) -> some View {
        FolderBadge(badge: badge, color: color)
            .background(selected ? color.opacity(0.15) : .clear,
                        in: RoundedRectangle(cornerRadius: 10))
            .overlay {
                if selected {
                    HStack {
                        Capsule().fill(color).frame(width: 3, height: 22)
                        Spacer()
                    }
                }
            }
    }

}

private struct SyncReloadIcon: View {
    let active: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.reducedTestAnimations) private var reducedTestAnimations

    private var animates: Bool { active && !reduceMotion && !reducedTestAnimations }

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30, paused: !animates)) { context in
            Image(systemName: "arrow.clockwise")
                .rotationEffect(.degrees(animates
                    ? context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1) * 360
                    : 0))
        }
        .accessibilityHidden(true)
    }
}

struct NewFolderSheet: View {
    var folder: FolderInfo? = nil
    @EnvironmentObject private var model: LibraryModel
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var color = folderColorPresets()[0].hex
    @State private var detent: PresentationDetent = .large
    @State private var saving = false
    private let colors = folderColorPresets()

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Folder name", text: $name)
                        .accessibilityIdentifier("new-folder-name")
                }
                Section("Color") {
                    if !colors.contains(where: { $0.hex == color }) {
                        Label {
                            Text("Current color (\(color))")
                        } icon: {
                            Circle().fill(Color(folderHex: color)).frame(width: 24, height: 24)
                        }
                    }
                    ForEach(colors, id: \.token) { choice in
                        Button { color = choice.hex } label: {
                            HStack(spacing: 12) {
                                // Shapes retain their fill, unlike tinted SF Symbols
                                // rendered as monochrome native picker/menu images.
                                Circle()
                                    .fill(Color(folderHex: choice.hex))
                                    .frame(width: 24, height: 24)
                                    .overlay {
                                        Circle().strokeBorder(.primary.opacity(0.15), lineWidth: 1)
                                    }
                                    .accessibilityHidden(true)
                                Text(choice.name).foregroundStyle(.primary)
                                Spacer()
                                if color == choice.hex {
                                    Image(systemName: "checkmark")
                                        .foregroundStyle(Color.accentColor)
                                        .accessibilityHidden(true)
                                }
                            }
                            .frame(minHeight: 32)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(choice.name)
                        .accessibilityAddTraits(color == choice.hex ? [.isSelected] : [])
                        .accessibilityIdentifier("folder-color-\(choice.name.lowercased())")
                    }
                }
            }
            .disabled(saving)
            .navigationTitle(folder == nil ? "New Folder" : "Edit Folder")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }.disabled(saving)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(folder == nil ? "Create" : "Save") {
                        saving = true
                        Task {
                            defer { saving = false }
                            if let folder {
                                if await model.editFolder(folder, name: name, color: color) { dismiss() }
                            } else {
                                await model.addFolder(name: name, color: color)
                                if model.errorMessage == nil { dismiss() }
                            }
                        }
                    }.disabled(saving || name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
            .onAppear {
                if let folder {
                    name = folder.name
                    color = folder.color
                }
            }
            .safeAreaInset(edge: .bottom) {
                if folder != nil {
                    Text("Changes the display name and color only. Files folders and bookmarks are not renamed.")
                        .font(.caption).foregroundStyle(.secondary).padding()
                }
            }
        }
        .interactiveDismissDisabled(saving)
        .presentationDetents([.medium, .large], selection: $detent)
        .presentationDragIndicator(.visible)
        .alert("Paper Trail", isPresented: Binding(
            get: { model.errorMessage != nil },
            set: { if !$0 { model.errorMessage = nil } }
        )) {
            Button("OK") { model.errorMessage = nil }
        } message: { Text(model.errorMessage ?? "") }
    }
}
