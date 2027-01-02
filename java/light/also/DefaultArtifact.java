package org.eclipse.aether.artifact;

/** Enough of Maven's own classes for plugins to say which libraries they want. */
public class DefaultArtifact implements Artifact {
    private final String all;
    public DefaultArtifact(String coords) { all = coords; }
    public DefaultArtifact(String group, String name, String kind, String version) { this(group + ":" + name + ":" + version); }
    public String toString() { return all; }
}
