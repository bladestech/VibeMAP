import org.gradle.jvm.toolchain.JavaLanguageVersion

plugins {
    java
}

group = "dev.vibemap"
version = "0.1.1"
description = "VibeMAP Paper plugin (vibecoded)"

base {
    archivesName = "VibeMAP"
}

java {
    toolchain {
        languageVersion = JavaLanguageVersion.of(25)
    }
    withSourcesJar()
}

repositories {
    maven("https://repo.papermc.io/repository/maven-public/")
    mavenCentral()
}

dependencies {
    compileOnly("io.papermc.paper:paper-api:26.1.2.build.74-stable")
    // Paper ships Gson at runtime, so it is not shaded.
    compileOnly("com.google.code.gson:gson:2.13.1")

    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher")
    testImplementation("com.google.code.gson:gson:2.13.1")
    testImplementation("io.papermc.paper:paper-api:26.1.2.build.74-stable")
}

tasks.withType<JavaCompile>().configureEach {
    options.encoding = "UTF-8"
    options.release = 25
}

tasks.test {
    useJUnitPlatform()
}

// Natives are produced by CI into plugin/natives/<os>-x86_64/<binary>. Copy them into the jar when present.
val nativesDir = layout.projectDirectory.dir("natives")

tasks.processResources {
    filteringCharset = "UTF-8"
    inputs.property("version", version)
    filesMatching("paper-plugin.yml") {
        expand("version" to version.toString(), "description" to description!!.toString())
    }
    if (nativesDir.asFile.exists()) {
        from(nativesDir) {
            into("natives")
        }
    }
}
