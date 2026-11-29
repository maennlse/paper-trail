// SPDX-License-Identifier: GPL-3.0-or-later
import SwiftUI
import UniformTypeIdentifiers

private extension UTType {
    static let paperTrailFolderReorder = UTType(
        exportedAs: "io.github.maennlse.paper-trail.folder-reorder",
        conformingTo: .data
    )
}

struct FolderRailOverlay: View {
    @EnvironmentObject private var model: LibraryModel
    let newFolder: () -> Void
    let sync: () -> Void
    let editFolder: (FolderInfo) -> Void
    @State private var draggedFolder: (path: String, token: UUID)?
    @State private var dropTarget: String?
    var body: some View {
        VStack(spacing: 14) {
            ScrollView(showsIndicators: false) {
                VStack(spacing: 14) {
                    tile(badge: "All", color: .blue,
                         selected: model.selectedFolder == nil) { model.select(nil) }
                        .accessibilityLabel("All Notes")
                    ForEach(model.folders, id: \.path) { folder in
                        Menu {
                            Button("Edit Folder…", systemImage: "pencil") { editFolder(folder) }
                            Button("Move Up", systemImage: "arrow.up") {
                                Task { await model.moveFolder(folder.path, by: -1) }
                            }.disabled(model.folders.first?.path == folder.path)
                            Button("Move Down", systemImage: "arrow.down") {
                                Task { await model.moveFolder(folder.path, by: 1) }
                            }.disabled(model.folders.last?.path == folder.path)
                        } label: {
                            tileLabel(badge: folder.badge,
                                      color: Color(folderHex: folder.color),
                                      selected: model.selectedFolder == folder.path)
                        } primaryAction: {
                            model.select(folder.path)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(folder.name)
                        .accessibilityAddTraits(model.selectedFolder == folder.path ? [.isSelected] : [])
                        .accessibilityAction(named: "Edit Folder") { editFolder(folder) }
                        .accessibilityAction(named: "Move Up") {
                            Task { await model.moveFolder(folder.path, by: -1) }
                        }
                        .accessibilityAction(named: "Move Down") {
                            Task { await model.moveFolder(folder.path, by: 1) }
                        }
                        .onDrag {
                            let drag = (path: folder.path, token: UUID())
                            draggedFolder = drag
                            let provider = NSItemProvider()
                            // Export only an opaque token, and only within this
                            // process. A folder path must never leave via a drag.
                            provider.registerDataRepresentation(
                                forTypeIdentifier: UTType.paperTrailFolderReorder.identifier,
                                visibility: .ownProcess
                            ) { completion in
                                completion(Data(drag.token.uuidString.utf8), nil)
                                return nil
                            }
                            return provider
                        } preview: {
                            FolderBadge(badge: folder.badge, color: Color(folderHex: folder.color))
                        }
                        .onDrop(of: [.paperTrailFolderReorder], isTargeted: Binding(
                            get: { dropTarget == folder.path },
                            set: { targeted in
                                if targeted { dropTarget = folder.path }
                                else if dropTarget == folder.path { dropTarget = nil }
                            }
                        )) { providers, location in
                            drop(providers, onto: folder.path, after: location.y >= 24)
                        }
                        .overlay {
                            if dropTarget == folder.path, draggedFolder?.path != folder.path {
                                RoundedRectangle(cornerRadius: 10)
                                    .stroke(Color.accentColor, lineWidth: 2)
                                    .allowsHitTesting(false)
                            }
                        }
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

    private func drop(_ providers: [NSItemProvider], onto target: String, after: Bool) -> Bool {
        guard let drag = draggedFolder, drag.path != target,
              let provider = providers.first(where: {
                  $0.hasItemConformingToTypeIdentifier(UTType.paperTrailFolderReorder.identifier)
              }) else { return false }
        provider.loadDataRepresentation(forTypeIdentifier: UTType.paperTrailFolderReorder.identifier) { data, error in
            guard error == nil, data == Data(drag.token.uuidString.utf8) else { return }
            Task { @MainActor in
                guard draggedFolder?.token == drag.token else { return }
                draggedFolder = nil
                dropTarget = nil
                await model.reorderFolder(drag.path, relativeTo: target, after: after)
            }
        }
        return true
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

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30, paused: !active || reduceMotion)) { context in
            Image(systemName: "arrow.clockwise")
                .rotationEffect(.degrees(active && !reduceMotion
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
